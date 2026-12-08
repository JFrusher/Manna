//! Milestone 1 Verification & Acceptance Test Suite (`SPEC.md` Section 8).

use std::time::Instant;

use manna_core::corpus::{BENCH_FIXTURE_10KB, TRAINING_CORPUS};
use manna_core::dict::{seal, unseal, MAX_DICT_BYTES};
use manna_core::{
    compress, decompress, decompress_into_slice, derive_key, pack_frame, pack_frame_with_key,
    unpack_frame, unpack_frame_with_key, CryptoError, FrameError, KdfProfile, FLAG_RAW, RsConfig, RsError,
    StaticDict, DEFAULT_BPE_COUNT,
};

fn build_test_dict() -> StaticDict {
    StaticDict::train(TRAINING_CORPUS, DEFAULT_BPE_COUNT).expect("dictionary training succeeds")
}

#[test]
fn dictionary_serializes_within_64kb_and_roundtrips() {
    let dict = build_test_dict();
    assert_eq!(dict.bpe_merges.len(), 4096);
    assert!(dict.macros.len() >= 248);

    let bin = dict.to_bytes().expect("serialize dict_v1.bin");
    assert!(
        bin.len() <= MAX_DICT_BYTES,
        "dict_v1.bin size {} exceeds 64 KB ({})",
        bin.len(),
        MAX_DICT_BYTES
    );

    let reloaded = StaticDict::from_bytes(&bin).expect("reload dict_v1.bin");
    assert_eq!(reloaded.bpe_merges.len(), dict.bpe_merges.len());
    assert_eq!(reloaded.macros.len(), dict.macros.len());

    // Corrupting 1 byte in dictionary body must be rejected by CRC-32.
    let mut bad_bin = bin.clone();
    bad_bin[30] ^= 0x01;
    assert!(StaticDict::from_bytes(&bad_bin).is_err());
}

#[test]
fn round_trip_varying_payload_sizes_100b_to_16kb() {
    let dict = build_test_dict();
    let base = format!("{}\n{}", BENCH_FIXTURE_10KB, TRAINING_CORPUS);
    let target_sizes = [100usize, 256, 1024, 4096, 10240, 16384];

    for (idx, &size) in target_sizes.iter().enumerate() {
        // Slice cleanly at char boundary >= size (or exact bytes up to size).
        let mut end = size.min(base.len());
        while !base.is_char_boundary(end) {
            end -= 1;
        }
        let payload = base[..end].as_bytes();
        assert!(!payload.is_empty());

        let salt = [0x11u8.wrapping_add(idx as u8); 16];
        let nonce = [0x22u8.wrapping_add(idx as u8); 12];
        let passphrase = b"grace-and-peace-test-key";

        let frame = pack_frame(
            &dict,
            payload,
            passphrase,
            &salt,
            &nonce,
            42,
            idx as u16,
            target_sizes.len() as u16,
            0x0001,
            KdfProfile::FastTest,
            RsConfig::STANDARD_255_223,
        )
        .expect("pack frame");

        // Zero unencrypted magic bytes check: must not start with ASCII header tags.
        assert_ne!(&frame[0..4], b"BBLT");
        assert_ne!(&frame[0..4], b"MND1");
        assert_ne!(&frame[0..4], b"MNNA");

        let decoded = unpack_frame(
            &dict,
            &frame,
            passphrase,
            KdfProfile::FastTest,
            RsConfig::STANDARD_255_223,
            &[],
        )
        .expect("unpack frame");

        assert_eq!(decoded.plaintext, payload, "mismatch at size {size}");
        assert_eq!(decoded.header.series_id, 42);
        assert_eq!(decoded.header.chunk_idx, idx as u16);
        assert_eq!(decoded.header.total_chunks, target_sizes.len() as u16);
        assert_eq!(decoded.header.flags, 0x0001);

        // Also verify zero-alloc slice decompression matches bit-exactly.
        let comp = compress(&dict, payload).unwrap();
        let mut slice_buf = vec![0u8; payload.len()];
        let written = decompress_into_slice(&dict, &comp, &mut slice_buf).unwrap();
        assert_eq!(&slice_buf[..written], payload);
    }
}

#[test]
fn compression_benchmark_10kb_under_2400_bytes() {
    let dict = build_test_dict();
    let raw = BENCH_FIXTURE_10KB.as_bytes();
    assert!(
        raw.len() >= 10_240,
        "benchmark fixture must be >= 10 KB, got {} bytes",
        raw.len()
    );

    let compressed = compress(&dict, raw).expect("compress 10KB fixture");
    let ratio = 1.0 - (compressed.len() as f64 / raw.len() as f64);
    println!(
        "[Bench] Raw: {} B | Compressed: {} B | Reduction: {:.2}%",
        raw.len(),
        compressed.len(),
        ratio * 100.0
    );

    assert!(
        compressed.len() < 2400,
        "compressed size {} B exceeds < 2400 B target (ratio {:.2}%)",
        compressed.len(),
        ratio * 100.0
    );
    assert!(
        ratio > 0.75,
        "compression reduction {:.2}% did not exceed > 75%",
        ratio * 100.0
    );

    let roundtrip = decompress(&dict, &compressed, 65536).expect("decompress");
    assert_eq!(roundtrip, raw);
}

#[test]
fn cryptographic_rejection_wrong_key_and_bit_flip_under_5ms() {
    let dict = build_test_dict();
    let payload = &BENCH_FIXTURE_10KB.as_bytes()[..2048];
    let salt = [0xA7u8; 16];
    let nonce = [0x5Bu8; 12];
    let right_pass = b"correct-passphrase";
    let wrong_pass = b"wrong-passphrase!";

    let right_key = derive_key(right_pass, &salt, KdfProfile::FastTest).unwrap();
    let wrong_key = derive_key(wrong_pass, &salt, KdfProfile::FastTest).unwrap();

    let frame = pack_frame_with_key(
        &dict,
        payload,
        &right_key,
        &salt,
        &nonce,
        7,
        0,
        1,
        0,
        RsConfig::STANDARD_255_223,
    )
    .unwrap();

    // 1. Wrong passphrase/key must fail Poly1305 authentication cleanly in < 5 ms.
    // Run 3 probes (taking best time to avoid parallel test-runner CPU preemption jitter)
    // and assert every single probe fails cleanly with AuthFailed.
    let mut best_ms = f64::MAX;
    for _ in 0..3 {
        let t0 = Instant::now();
        let res = unpack_frame_with_key(
            &dict,
            &frame,
            &wrong_key,
            RsConfig::STANDARD_255_223,
            &[],
        );
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(res, Err(FrameError::Crypto(CryptoError::AuthFailed)));
        if ms < best_ms {
            best_ms = ms;
        }
    }
    assert!(
        best_ms < 5.0,
        "wrong-key rejection took {best_ms:.3} ms (>= 5 ms)"
    );

    // 2. Also test fast KDF end-to-end wrong passphrase rejection < 5 ms.
    let mut best_kdf_ms = f64::MAX;
    for _ in 0..3 {
        let t1 = Instant::now();
        let res_kdf = unpack_frame(
            &dict,
            &frame,
            wrong_pass,
            KdfProfile::FastTest,
            RsConfig::STANDARD_255_223,
            &[],
        );
        let ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(res_kdf, Err(FrameError::Crypto(CryptoError::AuthFailed)));
        if ms < best_kdf_ms {
            best_kdf_ms = ms;
        }
    }
    assert!(
        best_kdf_ms < 5.0,
        "wrong-passphrase FastTest KDF rejection took {best_kdf_ms:.3} ms (>= 5 ms)"
    );

    // 3. Corrupt > t = 16 bytes in block 0 so RS recovery fails OR bypasses cleanly -> zero leakage.
    let mut bad_frame = frame.clone();
    let num_blocks = bad_frame.len().div_ceil(255);
    for k in 0..17 {
        let pos = k * num_blocks;
        bad_frame[pos] ^= 0x01;
    }
    let t2 = Instant::now();
    let res_corrupt = unpack_frame_with_key(
        &dict,
        &bad_frame,
        &right_key,
        RsConfig::STANDARD_255_223,
        &[],
    );
    let elapsed_corrupt = t2.elapsed();
    assert_eq!(res_corrupt, Err(FrameError::Fec(RsError::Uncorrectable)));
    assert!(elapsed_corrupt.as_secs_f64() * 1000.0 < 5.0);
}

#[test]
fn fec_recovers_100_percent_up_to_t_symbol_ceiling() {
    let dict = build_test_dict();
    let payload = &BENCH_FIXTURE_10KB.as_bytes()[..4096];
    let salt = [0x33u8; 16];
    let nonce = [0x44u8; 12];
    let key = derive_key(b"fec-test-key", &salt, KdfProfile::FastTest).unwrap();

    let rs_cfg = RsConfig::STANDARD_255_223; // t = 16 per interleaved block
    let frame = pack_frame_with_key(&dict, payload, &key, &salt, &nonce, 99, 0, 1, 0, rs_cfg)
        .unwrap();

    let num_blocks = frame.len().div_ceil(255);
    let data_len = frame.len() - num_blocks * (rs_cfg.nsym as usize);
    let t_max = rs_cfg.max_errors_per_block();
    assert_eq!(t_max, 16);

    // Corrupt `t_max = 16` pseudo-random bytes inside EVERY interleaved block (including SALT/NONCE/TAG/PARITY!).
    let mut corrupted = frame.clone();
    let mut total_injected = 0usize;
    for b in 0..num_blocks {
        // Collect byte indices belonging to block `b` (data + parity).
        let mut block_positions: Vec<usize> = (b..data_len).step_by(num_blocks).collect();
        let p_start = data_len + b * (rs_cfg.nsym as usize);
        for off in 0..(rs_cfg.nsym as usize) {
            block_positions.push(p_start + off);
        }
        // Deterministically pick `t_max` distinct positions across the block.
        let stride = block_positions.len() / t_max;
        for j in 0..t_max {
            let pos = block_positions[(j * stride + b * 3) % block_positions.len()];
            corrupted[pos] ^= 0x5Au8.wrapping_add((j * 17 + b) as u8);
            total_injected += 1;
        }
    }

    let decoded = unpack_frame_with_key(&dict, &corrupted, &key, rs_cfg, &[])
        .expect("100% FEC recovery at full t = 16 ceiling");
    assert_eq!(decoded.plaintext, payload);
    assert_eq!(decoded.rs_corrected_symbols, total_injected);
}

#[test]
fn production_argon2id_profile_smoke_test() {
    let dict = build_test_dict();
    let payload = b"Romans 8:28 - All things work together for good to them that love God.";
    let salt = [0x99u8; 16];
    let nonce = [0x88u8; 12];
    let pass = b"production-profile-passphrase";

    let frame = pack_frame(
        &dict,
        payload,
        pass,
        &salt,
        &nonce,
        1,
        0,
        1,
        0,
        KdfProfile::Production,
        RsConfig::STANDARD_255_223,
    )
    .unwrap();

    let decoded = unpack_frame(
        &dict,
        &frame,
        pass,
        KdfProfile::Production,
        RsConfig::STANDARD_255_223,
        &[],
    )
    .unwrap();
    assert_eq!(decoded.plaintext, payload);
}

#[test]
fn configurable_rs_overhead_and_c_ffi_roundtrip() {
    // Verify configurable RS parity overhead (14% to 30% in SPEC.md Section 4.2)
    for pct in [14u8, 20, 25, 30] {
        let cfg = RsConfig::from_overhead_percent(pct).expect("valid overhead");
        let dict = build_test_dict();
        let payload = &BENCH_FIXTURE_10KB.as_bytes()[..1500];
        let salt = [pct; 16];
        let nonce = [pct.wrapping_add(1); 12];
        let key = derive_key(b"overhead-test", &salt, KdfProfile::FastTest).unwrap();

        let frame = pack_frame_with_key(&dict, payload, &key, &salt, &nonce, 3, 1, 2, 0, cfg).unwrap();
        let decoded = unpack_frame_with_key(&dict, &frame, &key, cfg, &[]).unwrap();
        assert_eq!(decoded.plaintext, payload);
    }

    // Verify C/WASM ABI functions end-to-end
    unsafe {
        let handle = manna_core::wasm_api::pad_dict_default();
        assert!(handle >= 1);

        let msg = b"Romans 8:28 and John 3:16: grace and peace through faith in Christ Jesus.";
        let salt = [0x12u8; 16];
        let nonce = [0x34u8; 12];
        let pass = b"wasm-ffi-pass";
        let mut frame_len: usize = 0;
        let frame_ptr = manna_core::wasm_api::pad_pack_frame(
            handle,
            msg.as_ptr(),
            msg.len(),
            pass.as_ptr(),
            pass.len(),
            salt.as_ptr(),
            nonce.as_ptr(),
            77,
            0,
            1,
            0x02,
            32,
            1, // FastTest
            &mut frame_len,
        );
        assert!(!frame_ptr.is_null());

        let mut out_hdr = [0u8; 12];
        let mut out_len: usize = 0;
        let out_ptr = manna_core::wasm_api::pad_unpack_frame(
            handle,
            frame_ptr,
            frame_len,
            pass.as_ptr(),
            pass.len(),
            32,
            1,
            out_hdr.as_mut_ptr(),
            &mut out_len,
        );
        assert!(!out_ptr.is_null());
        let recovered = std::slice::from_raw_parts(out_ptr, out_len);
        assert_eq!(recovered, msg);

        manna_core::wasm_api::pad_free(frame_ptr, frame_len);
        manna_core::wasm_api::pad_free(out_ptr, out_len);
        manna_core::wasm_api::pad_dict_free(handle);
    }
}

/// Parity chunks are XOR bytes, not text: every byte value must survive the codec.
#[test]
fn arbitrary_binary_round_trips() {
    let dict = build_test_dict();
    let mut s = 0x9E37_79B9u32;
    let bytes: Vec<u8> = (0..4096)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            if i < 256 { i as u8 } else { s as u8 }
        })
        .collect();
    let packed = compress(&dict, &bytes).unwrap();
    println!("[binary] 4096 B -> {} B", packed.len());
    assert_eq!(decompress(&dict, &packed, 1 << 20).unwrap(), bytes);
}

/// Raw frames (parity chunks) skip the codec: XOR of compressed streams is incompressible
/// (measured: compressing it costs 1.75x its size), so it is stored as-is.
#[test]
fn raw_flag_frame_stores_payload_verbatim() {
    let dict = build_test_dict();
    let bytes: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
    let frame = pack_frame(&dict, &bytes, b"pw", &[1; 16], &[2; 12], 7, 3, 3, FLAG_RAW, KdfProfile::FastTest, RsConfig::STANDARD_255_223).unwrap();
    let d = unpack_frame(&dict, &frame, b"pw", KdfProfile::FastTest, RsConfig::STANDARD_255_223, &[]).unwrap();
    assert_eq!((d.plaintext.as_slice(), d.compressed_len, d.header.flags), (bytes.as_slice(), 1000, FLAG_RAW));
}

/// The shipped dictionary must be exactly the sealed output of training, and unreadable.
#[test]
fn shipped_dictionary_matches_training() {
    let trained = build_test_dict().to_bytes().unwrap();
    let shipped = StaticDict::default_shipped().expect("shipped dictionary loads").to_bytes().unwrap();
    assert!(
        shipped == trained,
        "src/default_dict.bin is stale: run `cargo run -p manna-cli -- train-dict --sealed --out crates/manna-core/src/default_dict.bin`"
    );
    let sealed = seal(&trained);
    assert!(!sealed.windows(5).any(|w| w == b"Jesus" || w == b"Psalm"));
    assert_eq!(unseal(&sealed).unwrap(), trained);
}
