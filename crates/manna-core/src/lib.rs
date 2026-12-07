//! `manna-core`: `#![no_std]`-compatible compression, Argon2id/ChaCha20-Poly1305
//! authenticated framing, and systematic Reed-Solomon FEC library.

#![cfg_attr(any(target_arch = "wasm32", not(feature = "std")), no_std)]

extern crate alloc;
#[cfg(all(not(target_arch = "wasm32"), feature = "std"))]
extern crate std;

pub mod bitstream;
pub mod codec;
pub mod corpus;
pub mod crypto;
pub mod dict;
pub mod frame;
pub mod gf256;
pub mod huffman;
pub mod rs;
pub mod tokenizer;
pub mod wasm_api;

pub use bitstream::{BitReader, BitWriter, CodecError};
pub use codec::{compress, decompress, decompress_into_slice, DEFAULT_MAX_DECOMPRESS_BYTES};
pub use crypto::{aead_decrypt, aead_encrypt, derive_key, CryptoError, DerivedKey, KdfProfile};
pub use dict::{StaticDict, CANONICAL_BOOKS, DEFAULT_BPE_COUNT, MAX_DICT_BYTES};
pub use frame::{
    pack_compressed_with_key, pack_frame, pack_frame_with_key, recover_fec_layer, unpack_frame,
    unpack_frame_with_key, DecodedFrame, EncHeader, FrameError, MIN_AUTH_FRAME_LEN, NONCE_LEN,
    SALT_LEN,
};
pub use huffman::{build_code_lengths, CanonicalHuffman, MAX_CODE_BITS};
pub use rs::{ReedSolomon, RsConfig, RsError};

/// Minimal `no_std` free-list allocator and panic handler for `wasm32-unknown-unknown` `cdylib`.
#[cfg(all(not(test), target_arch = "wasm32"))]
mod wasm_runtime {
    use core::alloc::{GlobalAlloc, Layout};
    use core::arch::wasm32;
    use core::cell::UnsafeCell;
    use core::panic::PanicInfo;
    use core::ptr;

    #[repr(C)]
    struct BlockHeader {
        size: usize,
        next: *mut BlockHeader,
    }

    struct WasmAllocator {
        free_list: UnsafeCell<*mut BlockHeader>,
    }

    // SAFETY: wasm32-unknown-unknown without atomics is single-threaded.
    unsafe impl Sync for WasmAllocator {}

    const HEADER_SIZE: usize = core::mem::size_of::<BlockHeader>();

    #[inline]
    fn align_up(val: usize, align: usize) -> usize {
        (val + align - 1) & !(align - 1)
    }

    unsafe impl GlobalAlloc for WasmAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let align = layout.align().max(core::mem::align_of::<BlockHeader>());
            let req_size = align_up(layout.size().max(HEADER_SIZE), align);

            // First-fit search in free list (for standard alignments <= HEADER_SIZE * 2).
            if align <= 16 {
                let mut prev: *mut *mut BlockHeader = self.free_list.get();
                let mut cur = *prev;
                while !cur.is_null() {
                    if (*cur).size >= req_size {
                        *prev = (*cur).next;
                        return (cur as *mut u8).add(16);
                    }
                    prev = &mut (*cur).next;
                    cur = *prev;
                }
            }

            let total = req_size + 16 + align;
            let pages = total.div_ceil(65_536).max(1);
            let old_pages = wasm32::memory_grow(0, pages);
            if old_pages == usize::MAX {
                return ptr::null_mut();
            }
            let base = (old_pages * 65_536) as *mut u8;
            let user_ptr = align_up(base as usize + 16, align) as *mut u8;
            let hdr = user_ptr.sub(16) as *mut BlockHeader;
            (*hdr).size = pages * 65_536 - (user_ptr as usize - base as usize);
            (*hdr).next = ptr::null_mut();
            user_ptr
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if ptr.is_null() || layout.align() > 16 {
                return;
            }
            let hdr = ptr.sub(16) as *mut BlockHeader;
            (*hdr).next = *self.free_list.get();
            *self.free_list.get() = hdr;
        }
    }

    #[global_allocator]
    static ALLOCATOR: WasmAllocator = WasmAllocator {
        free_list: UnsafeCell::new(ptr::null_mut()),
    };

    #[panic_handler]
    fn panic(_info: &PanicInfo) -> ! {
        wasm32::unreachable()
    }
}
