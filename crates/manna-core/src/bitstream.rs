//! Bit-level I/O (`BitWriter` and `BitReader`) operating MSB-first.
//!
//! Designed for `#![no_std]` + `alloc` environments and zero-allocation reading.

use alloc::vec::Vec;
use core::fmt;

/// Errors returned by bit-level and compression codecs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    /// Input bitstream ended unexpectedly before decoding a complete token or EOF.
    UnexpectedEof,
    /// Encountered an invalid Huffman code or corrupted bitstream.
    InvalidBitstream,
    /// Dictionary binary failed validation (bad magic, version, checksum, or truncated).
    InvalidDictionary,
    /// Output buffer exceeded maximum allowed size or caller capacity.
    OutputTooLarge,
    /// Input data is malformed (e.g., invalid UTF-8 where UTF-8 is required).
    InvalidInput,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of bitstream"),
            Self::InvalidBitstream => write!(f, "invalid compressed bitstream"),
            Self::InvalidDictionary => write!(f, "invalid or corrupted dictionary"),
            Self::OutputTooLarge => write!(f, "decompressed output exceeds buffer limit"),
            Self::InvalidInput => write!(f, "invalid codec input"),
        }
    }
}

/// MSB-first bit-level writer backed by a byte `Vec`.
#[derive(Debug, Clone)]
pub struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    bits_in_acc: u8,
}

impl BitWriter {
    /// Creates a new `BitWriter` with pre-allocated byte capacity.
    pub fn with_capacity(bytes: usize) -> Self {
        Self {
            buf: Vec::with_capacity(bytes),
            acc: 0,
            bits_in_acc: 0,
        }
    }

    /// Writes the lowest `len` bits (`0..=32`) of `value` in MSB-first order.
    #[inline]
    pub fn write_bits(&mut self, value: u32, len: u8) {
        debug_assert!(len <= 32);
        if len == 0 {
            return;
        }
        let mask = if len == 32 {
            u32::MAX as u64
        } else {
            (1u64 << len) - 1
        };
        self.acc = (self.acc << len) | ((value as u64) & mask);
        self.bits_in_acc += len;

        while self.bits_in_acc >= 8 {
            self.bits_in_acc -= 8;
            let byte = (self.acc >> self.bits_in_acc) as u8;
            self.buf.push(byte);
            if self.bits_in_acc == 0 {
                self.acc = 0;
            } else {
                self.acc &= (1u64 << self.bits_in_acc) - 1;
            }
        }
    }

    /// Writes a single bit.
    #[inline]
    pub fn write_bit(&mut self, bit: bool) {
        self.write_bits(u32::from(bit), 1);
    }

    /// Returns the total number of bits written so far.
    #[inline]
    pub fn bit_len(&self) -> usize {
        self.buf.len() * 8 + self.bits_in_acc as usize
    }

    /// Flushes any partial byte (zero-padded in LSBs) and returns the encoded byte buffer.
    pub fn finish(mut self) -> Vec<u8> {
        if self.bits_in_acc > 0 {
            let pad = 8 - self.bits_in_acc;
            let byte = (self.acc << pad) as u8;
            self.buf.push(byte);
            self.acc = 0;
            self.bits_in_acc = 0;
        }
        self.buf
    }
}

/// Zero-allocation MSB-first bit-level reader over an immutable byte slice.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    acc: u64,
    bits_in_acc: u8,
}

impl<'a> BitReader<'a> {
    /// Creates a new `BitReader` positioned at the start of `data`.
    #[inline]
    pub fn new(data: &'a [u8]) -> Self {
        let mut reader = Self {
            data,
            byte_pos: 0,
            acc: 0,
            bits_in_acc: 0,
        };
        reader.refill();
        reader
    }

    /// Refills the 64-bit accumulator so at least 56 bits are buffered when available.
    #[inline]
    fn refill(&mut self) {
        while self.bits_in_acc <= 56 && self.byte_pos < self.data.len() {
            self.acc = (self.acc << 8) | (self.data[self.byte_pos] as u64);
            self.byte_pos += 1;
            self.bits_in_acc += 8;
        }
    }

    /// Returns the number of unread bits remaining in the underlying slice.
    #[inline]
    pub fn bits_remaining(&self) -> usize {
        (self.data.len() - self.byte_pos) * 8 + self.bits_in_acc as usize
    }

    /// Peeks up to `len` bits (`1..=32`) MSB-first without advancing the cursor.
    ///
    /// If fewer than `len` bits remain in the stream, trailing bits are zero-padded.
    /// Callers must validate actual availability via `consume_bits` or `bits_remaining`.
    #[inline]
    pub fn peek_bits(&mut self, len: u8) -> u32 {
        debug_assert!((1..=32).contains(&len));
        if self.bits_in_acc < len {
            self.refill();
        }
        if self.bits_in_acc >= len {
            let shift = self.bits_in_acc - len;
            let mask = if len == 32 {
                u64::MAX >> 32
            } else {
                (1u64 << len) - 1
            };
            ((self.acc >> shift) & mask) as u32
        } else {
            let shift = len - self.bits_in_acc;
            let mask = if self.bits_in_acc == 0 {
                0
            } else {
                (1u64 << self.bits_in_acc) - 1
            };
            ((self.acc & mask) << shift) as u32
        }
    }

    /// Consumes `len` bits (`0..=32`) previously peeked.
    #[inline]
    pub fn consume_bits(&mut self, len: u8) -> Result<(), CodecError> {
        debug_assert!(len <= 32);
        if len == 0 {
            return Ok(());
        }
        if self.bits_in_acc < len {
            self.refill();
        }
        if self.bits_in_acc < len {
            return Err(CodecError::UnexpectedEof);
        }
        self.bits_in_acc -= len;
        if self.bits_in_acc == 0 {
            self.acc = 0;
        } else {
            self.acc &= (1u64 << self.bits_in_acc) - 1;
        }
        Ok(())
    }

    /// Reads `len` bits (`0..=32`) in MSB-first order.
    #[inline]
    pub fn read_bits(&mut self, len: u8) -> Result<u32, CodecError> {
        if len == 0 {
            return Ok(0);
        }
        if self.bits_in_acc < len {
            self.refill();
        }
        if self.bits_in_acc < len {
            return Err(CodecError::UnexpectedEof);
        }
        self.bits_in_acc -= len;
        let mask = if len == 32 {
            u32::MAX as u64
        } else {
            (1u64 << len) - 1
        };
        let val = ((self.acc >> self.bits_in_acc) & mask) as u32;
        if self.bits_in_acc == 0 {
            self.acc = 0;
        } else {
            self.acc &= (1u64 << self.bits_in_acc) - 1;
        }
        Ok(val)
    }

    /// Reads a single bit.
    #[inline]
    pub fn read_bit(&mut self) -> Result<bool, CodecError> {
        Ok(self.read_bits(1)? != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_mixed_bit_widths() {
        let mut w = BitWriter::with_capacity(16);
        w.write_bits(0b101, 3);
        w.write_bits(0xAB, 8);
        w.write_bits(1, 1);
        w.write_bits(0x12345, 20);
        w.write_bits(0b11, 2);
        let bytes = w.finish();

        let mut r = BitReader::new(&bytes);
        assert_eq!(r.read_bits(3).unwrap(), 0b101);
        assert_eq!(r.peek_bits(8), 0xAB);
        r.consume_bits(8).unwrap();
        assert!(r.read_bit().unwrap());
        assert_eq!(r.read_bits(20).unwrap(), 0x12345);
        assert_eq!(r.read_bits(2).unwrap(), 0b11);
        assert!(r.bits_remaining() < 8);
    }

    #[test]
    fn eof_returns_error() {
        let data = [0xF0u8];
        let mut r = BitReader::new(&data);
        assert_eq!(r.read_bits(4).unwrap(), 0x0F);
        assert_eq!(r.read_bits(5), Err(CodecError::UnexpectedEof));
    }
}
