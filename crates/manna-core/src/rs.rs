//! Systematic Reed-Solomon `RS(255, k)` encoder & error/erasure decoder over `GF(2^8)`.
//!
//! Supports `RS(255, 223)` (`nsym = 32`, `t = 16` symbol error correction) as well as
//! configurable parity overhead (e.g., `14%` to `30%+`) with in-place interleaved block
//! striping so the authenticated wire payload remains contiguous.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::gf256;

/// Errors returned by Reed-Solomon encoding/decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsError {
    /// Invalid Reed-Solomon configuration (e.g. odd or out-of-range parity symbol count).
    InvalidConfig,
    /// Input frame length is invalid for the configured Reed-Solomon block geometry.
    InvalidLength,
    /// Corruption exceeded Reed-Solomon recovery capacity (`2 * errors + erasures > nsym`).
    Uncorrectable,
}

impl fmt::Display for RsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig => write!(f, "invalid Reed-Solomon configuration"),
            Self::InvalidLength => write!(f, "invalid frame length for Reed-Solomon decoding"),
            Self::Uncorrectable => write!(f, "Reed-Solomon errors exceed correction capacity"),
        }
    }
}

/// Configuration for systematic Reed-Solomon `RS(255, 255 - nsym)` framing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsConfig {
    /// Number of parity symbols per 255-byte codeword (`2 <= nsym <= 128`, must be even).
    /// Standard `RS(255, 223)` uses `nsym = 32` (`t = 16`, ~14.3% overhead).
    pub nsym: u8,
}

impl RsConfig {
    /// Standard `RS(255, 223)` configuration (`nsym = 32`, `t = 16` symbols per block, ~14.3% overhead).
    pub const STANDARD_255_223: Self = Self { nsym: 32 };

    /// High-resilience `RS(255, 191)` configuration (`nsym = 64`, `t = 32` symbols per block, ~33.5% overhead).
    pub const HIGH_255_191: Self = Self { nsym: 64 };

    /// Constructs a configuration from an even parity symbol count `nsym` (`2..=128`).
    pub fn new(nsym: u8) -> Result<Self, RsError> {
        if !(2..=128).contains(&nsym) || nsym % 2 != 0 {
            return Err(RsError::InvalidConfig);
        }
        Ok(Self { nsym })
    }

    /// Constructs a configuration targeting a parity overhead percentage (`14..=30` -> `RS(255, k)`).
    ///
    /// Overhead is defined relative to data capacity `nsym / (255 - nsym)`.
    /// For example: `14%` -> `nsym = 32` (`14.3%`), `20%` -> `nsym = 42` (`19.7%`), `30%` -> `nsym = 58` (`29.4%`).
    pub fn from_overhead_percent(percent: u8) -> Result<Self, RsError> {
        if !(1..=100).contains(&percent) {
            return Err(RsError::InvalidConfig);
        }
        // Solve nsym / (255 - nsym) ≈ percent / 100 => nsym ≈ 255 * percent / (100 + percent)
        let raw = (255u32 * percent as u32 + (100 + percent as u32) / 2) / (100 + percent as u32);
        let mut even = (raw as u8) & !1;
        if even < 2 {
            even = 2;
        }
        if even > 128 {
            even = 128;
        }
        Self::new(even)
    }

    /// Maximum data bytes per RS block (`k = 255 - nsym`).
    #[inline]
    pub const fn max_data_per_block(&self) -> usize {
        255 - self.nsym as usize
    }

    /// Symbol error correction ceiling per block (`t = nsym / 2`).
    #[inline]
    pub const fn max_errors_per_block(&self) -> usize {
        (self.nsym as usize) / 2
    }
}

/// Systematic Reed-Solomon encoder/decoder (`RS(255, k)`).
#[derive(Debug, Clone)]
pub struct ReedSolomon {
    config: RsConfig,
    /// Generator polynomial `g(x)` of degree `nsym`, stored highest-degree first (`gen[0] == 1`).
    gen_poly: Vec<u8>,
}

impl ReedSolomon {
    /// Creates a new `ReedSolomon` codec for `config`.
    pub fn new(config: RsConfig) -> Result<Self, RsError> {
        if !(2..=128).contains(&config.nsym) || config.nsym % 2 != 0 {
            return Err(RsError::InvalidConfig);
        }
        let gen_poly = build_generator_poly(config.nsym as usize);
        Ok(Self { config, gen_poly })
    }

    /// Returns the configuration.
    #[inline]
    pub fn config(&self) -> RsConfig {
        self.config
    }

    /// Encodes a single shortened block (`msg.len() <= 255 - nsym`), returning its `nsym` parity bytes.
    pub fn encode_block(&self, msg: &[u8]) -> Result<Vec<u8>, RsError> {
        let nsym = self.config.nsym as usize;
        if msg.len() > 255 - nsym {
            return Err(RsError::InvalidLength);
        }
        let mut rem = vec![0u8; msg.len() + nsym];
        rem[..msg.len()].copy_from_slice(msg);

        for i in 0..msg.len() {
            let coef = rem[i];
            if coef != 0 {
                for j in 1..self.gen_poly.len() {
                    rem[i + j] ^= gf256::mul(self.gen_poly[j], coef);
                }
            }
        }
        Ok(rem[msg.len()..].to_vec())
    }

    /// Decodes a single shortened codeword (`codeword = data || parity`, length `<= 255`) in place,
    /// optionally using known `erasures` (byte indices in `0..codeword.len()`).
    ///
    /// Returns the total number of corrected symbols (errors + erasures).
    pub fn decode_block(
        &self,
        codeword: &mut [u8],
        erasures: &[usize],
    ) -> Result<usize, RsError> {
        let nsym = self.config.nsym as usize;
        let n = codeword.len();
        if n <= nsym || n > 255 {
            return Err(RsError::InvalidLength);
        }
        if erasures.len() > nsym {
            return Err(RsError::Uncorrectable);
        }
        for &pos in erasures {
            if pos >= n {
                return Err(RsError::InvalidLength);
            }
        }

        let synd = self.compute_syndromes(codeword);
        if synd.iter().all(|&s| s == 0) {
            return Ok(0);
        }

        // Convert erasure byte positions to X_m = alpha^(n - 1 - pos).
        let mut eras_x = Vec::with_capacity(erasures.len());
        for &pos in erasures {
            eras_x.push(gf256::exp((n - 1 - pos) as i32));
        }

        // Build erasure locator polynomial (lowest-degree first: eras_loc[0] == 1).
        let mut eras_loc = vec![1u8];
        for &x_m in &eras_x {
            // eras_loc *= (1 + x_m * x)
            let mut next = vec![0u8; eras_loc.len() + 1];
            for (i, &c) in eras_loc.iter().enumerate() {
                next[i] ^= c;
                next[i + 1] ^= gf256::mul(c, x_m);
            }
            eras_loc = next;
        }

        // Berlekamp-Massey initialized with erasure locator.
        let eras_count = erasures.len();
        let mut err_loc = eras_loc.clone();
        let mut old_loc = eras_loc;
        let mut num_unknown_err = 0usize;

        for i in 0..(nsym - eras_count) {
            old_loc.insert(0, 0);
            let k = i + eras_count;

            let mut delta = 0u8;
            for j in 0..err_loc.len() {
                delta ^= gf256::mul(err_loc[j], synd[k - j]);
            }

            if delta != 0 {
                let mut new_loc = vec![0u8; err_loc.len().max(old_loc.len())];
                for (idx, &v) in err_loc.iter().enumerate() {
                    new_loc[idx] ^= v;
                }
                for (idx, &v) in old_loc.iter().enumerate() {
                    new_loc[idx] ^= gf256::mul(delta, v);
                }

                if 2 * num_unknown_err <= i {
                    num_unknown_err = i + 1 - num_unknown_err;
                    let inv_delta = gf256::inv(delta);
                    old_loc = err_loc.iter().map(|&c| gf256::mul(c, inv_delta)).collect();
                }
                err_loc = new_loc;
            }
        }

        // Trim trailing zero coefficients (if any).
        while err_loc.len() > 1 && *err_loc.last().unwrap() == 0 {
            err_loc.pop();
        }
        let total_deg = err_loc.len() - 1;
        if total_deg > nsym || 2 * num_unknown_err + eras_count > nsym {
            return Err(RsError::Uncorrectable);
        }

        // Chien search: find roots alpha^(-j) for j in 0..n -> X_k = alpha^j -> pos = n - 1 - j.
        let mut err_pos = Vec::with_capacity(total_deg);
        for j in 0..n {
            let x_inv = gf256::exp(-(j as i32));
            if eval_poly_low(&err_loc, x_inv) == 0 {
                err_pos.push(n - 1 - j);
            }
        }
        if err_pos.len() != total_deg {
            return Err(RsError::Uncorrectable);
        }

        // Error evaluator Omega(x) = (S(x) * err_loc(x)) mod x^nsym (lowest-degree first).
        let mut omega = vec![0u8; nsym];
        for (i, &s_i) in synd.iter().enumerate() {
            if s_i == 0 {
                continue;
            }
            for (j, &l_j) in err_loc.iter().enumerate() {
                if i + j < nsym {
                    omega[i + j] ^= gf256::mul(s_i, l_j);
                }
            }
        }

        // Formal derivative err_loc'(x) in GF(2^8): sum_{m>=0} err_loc[2m+1] * x^(2m).
        let mut err_loc_prime = Vec::with_capacity(err_loc.len());
        let mut idx = 1usize;
        while idx < err_loc.len() {
            err_loc_prime.push(err_loc[idx]);
            if idx + 1 < err_loc.len() {
                err_loc_prime.push(0);
            }
            idx += 2;
        }
        if err_loc_prime.is_empty() {
            return Err(RsError::Uncorrectable);
        }

        // Forney algorithm: e_k = X_k * Omega(X_k^-1) / err_loc'(X_k^-1) (since fcr = 0).
        for &pos in &err_pos {
            let pow_j = (n - 1 - pos) as i32;
            let x_k = gf256::exp(pow_j);
            let x_k_inv = gf256::exp(-pow_j);
            let num = gf256::mul(x_k, eval_poly_low(&omega, x_k_inv));
            let den = eval_poly_low(&err_loc_prime, x_k_inv);
            if den == 0 {
                return Err(RsError::Uncorrectable);
            }
            let mag = gf256::div(num, den);
            codeword[pos] ^= mag;
        }

        // Re-verify syndromes are identically zero.
        let check = self.compute_syndromes(codeword);
        if check.iter().any(|&s| s != 0) {
            return Err(RsError::Uncorrectable);
        }

        Ok(err_pos.len())
    }

    /// Computes systematic interleaved `RS_PARITY` bytes for an arbitrary-length authenticated payload.
    ///
    /// Returns ONLY the `P = B * nsym` parity bytes; the caller appends them directly after `data`.
    pub fn encode_interleaved(&self, data: &[u8]) -> Result<Vec<u8>, RsError> {
        if data.is_empty() {
            return Err(RsError::InvalidLength);
        }
        let k_max = self.config.max_data_per_block();
        let nsym = self.config.nsym as usize;
        let num_blocks = data.len().div_ceil(k_max);

        let mut parity = Vec::with_capacity(num_blocks * nsym);
        let mut block_buf = Vec::with_capacity(k_max);

        for b in 0..num_blocks {
            block_buf.clear();
            let mut idx = b;
            while idx < data.len() {
                block_buf.push(data[idx]);
                idx += num_blocks;
            }
            let p = self.encode_block(&block_buf)?;
            parity.extend_from_slice(&p);
        }

        Ok(parity)
    }

    /// Recovers the authenticated payload bytes (`data_len` bytes) from a potentially corrupted
    /// wire frame (`data || rs_parity`), returning the recovered `data` buffer and total
    /// corrected symbol count.
    pub fn decode_interleaved(
        &self,
        frame: &[u8],
        erasure_positions: &[usize],
    ) -> Result<(Vec<u8>, usize), RsError> {
        let nsym = self.config.nsym as usize;
        let k_max = self.config.max_data_per_block();
        if frame.is_empty() {
            return Err(RsError::InvalidLength);
        }

        // Uniquely deduce number of interleaved blocks `B` and `data_len` from `frame.len()`.
        let num_blocks = frame.len().div_ceil(255);
        let parity_len = num_blocks * nsym;
        if frame.len() <= parity_len {
            return Err(RsError::InvalidLength);
        }
        let data_len = frame.len() - parity_len;
        if data_len.div_ceil(k_max) != num_blocks {
            return Err(RsError::InvalidLength);
        }

        let mut data_out = frame[..data_len].to_vec();
        let parity_slice = &frame[data_len..];

        // Partition known erasure positions per block.
        let mut block_erasures: Vec<Vec<usize>> = vec![Vec::new(); num_blocks];
        for &pos in erasure_positions {
            if pos >= frame.len() {
                return Err(RsError::InvalidLength);
            }
            if pos < data_len {
                let b = pos % num_blocks;
                let local_idx = pos / num_blocks;
                block_erasures[b].push(local_idx);
            } else {
                let p_off = pos - data_len;
                let b = p_off / nsym;
                let p_local = p_off % nsym;
                let block_data_len = block_len(data_len, num_blocks, b);
                block_erasures[b].push(block_data_len + p_local);
            }
        }

        let mut total_corrected = 0usize;
        let mut cw = Vec::with_capacity(255);

        for b in 0..num_blocks {
            cw.clear();
            let mut idx = b;
            while idx < data_len {
                cw.push(data_out[idx]);
                idx += num_blocks;
            }
            let block_data_len = cw.len();
            let p_start = b * nsym;
            cw.extend_from_slice(&parity_slice[p_start..p_start + nsym]);

            let corrected = self.decode_block(&mut cw, &block_erasures[b])?;
            total_corrected += corrected;

            // Write corrected data symbols back into `data_out`.
            let mut out_idx = b;
            for &byte in &cw[..block_data_len] {
                data_out[out_idx] = byte;
                out_idx += num_blocks;
            }
        }

        Ok((data_out, total_corrected))
    }

    /// Returns the byte length of `data || rs_parity` for a given `data_len`.
    #[inline]
    pub fn framed_len(&self, data_len: usize) -> usize {
        let k_max = self.config.max_data_per_block();
        let num_blocks = data_len.div_ceil(k_max);
        data_len + num_blocks * (self.config.nsym as usize)
    }

    fn compute_syndromes(&self, codeword: &[u8]) -> Vec<u8> {
        let nsym = self.config.nsym as usize;
        let mut synd = vec![0u8; nsym];
        for (i, slot) in synd.iter_mut().enumerate() {
            let root = gf256::exp(i as i32);
            *slot = eval_poly_high(codeword, root);
        }
        synd
    }
}

#[inline]
fn block_len(data_len: usize, num_blocks: usize, block_idx: usize) -> usize {
    let base = data_len / num_blocks;
    let rem = data_len % num_blocks;
    base + usize::from(block_idx < rem)
}

/// Evaluates polynomial stored highest-degree first (`p[0] * x^(n-1) + ... + p[n-1]`).
#[inline]
fn eval_poly_high(poly: &[u8], x: u8) -> u8 {
    let mut acc = 0u8;
    for &c in poly {
        acc = gf256::mul(acc, x) ^ c;
    }
    acc
}

/// Evaluates polynomial stored lowest-degree first (`p[0] + p[1]*x + ...`).
#[inline]
fn eval_poly_low(poly: &[u8], x: u8) -> u8 {
    let mut acc = 0u8;
    let mut pow_x = 1u8;
    for &c in poly {
        acc ^= gf256::mul(c, pow_x);
        pow_x = gf256::mul(pow_x, x);
    }
    acc
}

fn build_generator_poly(nsym: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..nsym {
        let root = gf256::exp(i as i32);
        // g = g * (x + root) in highest-degree-first order
        let mut next = vec![0u8; g.len() + 1];
        for (idx, &c) in g.iter().enumerate() {
            next[idx] ^= c;
            next[idx + 1] ^= gf256::mul(c, root);
        }
        g = next;
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rs_255_223_recovers_up_to_t_16_errors() {
        let rs = ReedSolomon::new(RsConfig::STANDARD_255_223).unwrap();
        let msg: Vec<u8> = (0..223u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
        let parity = rs.encode_block(&msg).unwrap();
        assert_eq!(parity.len(), 32);

        let mut cw = msg.clone();
        cw.extend_from_slice(&parity);

        // Corrupt 16 distributed bytes (max t = (255 - 223) / 2 = 16).
        let mut corrupted = cw.clone();
        for k in 0..16 {
            let pos = k * 15 + 3;
            corrupted[pos] ^= 0xA5u8.wrapping_add(k as u8);
        }

        let fixed = rs.decode_block(&mut corrupted, &[]).unwrap();
        assert_eq!(fixed, 16);
        assert_eq!(corrupted, cw);
    }

    #[test]
    fn rs_exceeding_t_fails_cleanly() {
        let rs = ReedSolomon::new(RsConfig::STANDARD_255_223).unwrap();
        let msg = vec![0x42u8; 200];
        let parity = rs.encode_block(&msg).unwrap();
        let mut cw = msg;
        cw.extend_from_slice(&parity);

        // Corrupt 17 symbols (> t = 16).
        for k in 0..17 {
            cw[k * 12] ^= 0xFF;
        }
        assert_eq!(rs.decode_block(&mut cw, &[]), Err(RsError::Uncorrectable));
    }

    #[test]
    fn rs_erasures_plus_errors_and_interleaving() {
        let rs = ReedSolomon::new(RsConfig::STANDARD_255_223).unwrap();
        let data: Vec<u8> = (0..1100u16).map(|i| (i * 13 + 7) as u8).collect();
        let parity = rs.encode_interleaved(&data).unwrap();
        let mut frame = data.clone();
        frame.extend_from_slice(&parity);

        // Burst erasure of 40 contiguous bytes across 5 interleaved blocks (8 erasures/block <= 32).
        let erasures: Vec<usize> = (100..140).collect();
        for &pos in &erasures {
            frame[pos] = 0;
        }
        // Plus 4 random unknown errors per block.
        for b in 0..5 {
            frame[b + 5 * 10] ^= 0x5A;
            frame[b + 5 * 40] ^= 0xC3;
            frame[b + 5 * 70] ^= 0x7E;
            frame[b + 5 * 120] ^= 0x19;
        }

        let (recovered, _) = rs.decode_interleaved(&frame, &erasures).unwrap();
        assert_eq!(recovered, data);
    }
}
