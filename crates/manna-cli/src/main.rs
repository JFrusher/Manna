//! `manna-cli`: Native CLI for training static dictionaries, packing/unpacking
//! `.mn` portion payloads, and running compression & corruption benchmarks.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use manna_core::corpus::{BENCH_FIXTURE_10KB, TRAINING_CORPUS};
use manna_core::{
    compress, decompress, derive_key, pack_frame, pack_frame_with_key, unpack_frame,
    unpack_frame_with_key, KdfProfile, RsConfig, StaticDict, DEFAULT_BPE_COUNT, MAX_DICT_BYTES,
    NONCE_LEN, SALT_LEN,
};

fn print_usage() {
    eprintln!(
        "manna-cli — Manna Milestone 1 Codec CLI\n\
         \n\
         USAGE:\n\
           manna-cli train-dict [--corpus <path>] [--out <dict_v1.bin>] [--sealed]\n\
           manna-cli pack --in <input.txt> --out <portion.mn> --pass <passphrase> [--dict <dict_v1.bin>] [--series <u32>] [--chunk <u16>] [--total <u16>] [--overhead <14..30>] [--fast-kdf]\n\
           manna-cli unpack --in <portion.mn> --out <output.txt> --pass <passphrase> [--dict <dict_v1.bin>] [--overhead <14..30>] [--fast-kdf]\n\
           manna-cli bench [--overhead <14..30>] [--fast-kdf]\n\
           manna-cli new-key\n"
    );
}

fn fill_random(buf: &mut [u8]) {
    getrandom::getrandom(buf).expect("OS CSPRNG unavailable");
}

fn load_or_train_dict(path: Option<&str>) -> StaticDict {
    match path {
        Some(p) => {
            let bytes = fs::read(p).unwrap_or_else(|e| {
                eprintln!("Failed to read dictionary {p}: {e}");
                process::exit(1);
            });
            StaticDict::from_bytes(&bytes).unwrap_or_else(|e| {
                eprintln!("Invalid dictionary {p}: {e}");
                process::exit(1);
            })
        }
        None => StaticDict::train(TRAINING_CORPUS, DEFAULT_BPE_COUNT)
            .expect("default dictionary training failed"),
    }
}

fn parse_flag(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == name && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn cmd_train_dict(args: &[String]) {
    let corpus_path = parse_flag(args, "--corpus");
    let out_path = parse_flag(args, "--out").unwrap_or_else(|| "dict_v1.bin".to_string());

    let corpus_owned;
    let corpus_str = match corpus_path {
        Some(p) => {
            corpus_owned = fs::read_to_string(&p).unwrap_or_else(|e| {
                eprintln!("Failed to read corpus {p}: {e}");
                process::exit(1);
            });
            corpus_owned.as_str()
        }
        None => TRAINING_CORPUS,
    };

    let t0 = Instant::now();
    let dict = StaticDict::train(corpus_str, DEFAULT_BPE_COUNT).expect("training failed");
    let mut bin = dict.to_bytes().expect("serialization failed");
    if has_flag(args, "--sealed") {
        bin = manna_core::dict::seal(&bin);
    }
    let elapsed = t0.elapsed();

    fs::write(&out_path, &bin).unwrap_or_else(|e| {
        eprintln!("Failed to write {out_path}: {e}");
        process::exit(1);
    });

    println!(
        "Trained static dictionary -> {} ({} bytes / {} KB limit) in {:.1} ms",
        out_path,
        bin.len(),
        MAX_DICT_BYTES / 1024,
        elapsed.as_secs_f64() * 1000.0
    );
    println!(
        "  Macros: {} (books + abbrs + phrases) | BPE merges: {} | Symbols: {}",
        dict.macros.len(),
        dict.bpe_merges.len(),
        dict.num_symbols()
    );
}

fn cmd_pack(args: &[String]) {
    let in_path = parse_flag(args, "--in").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    let out_path = parse_flag(args, "--out").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    let pass = parse_flag(args, "--pass").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    if let Err(e) = manna_core::passphrase::check_key(pass.as_bytes()) {
        eprintln!(
            "error: --pass must be {}+ distinct lowercase words from the built-in list, single spaces ({e:?}). Run `manna-cli new-key` to make one.",
            manna_core::passphrase::MIN_WORDS
        );
        process::exit(1);
    }
    let dict_path = parse_flag(args, "--dict");
    let series_id: u32 = parse_flag(args, "--series")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let chunk_idx: u16 = parse_flag(args, "--chunk")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let total_chunks: u16 = parse_flag(args, "--total")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let overhead: u8 = parse_flag(args, "--overhead")
        .and_then(|s| s.parse().ok())
        .unwrap_or(14);
    let kdf = if has_flag(args, "--fast-kdf") {
        KdfProfile::FastTest
    } else {
        KdfProfile::Production
    };

    let rs_cfg = if overhead == 14 {
        RsConfig::STANDARD_255_223
    } else {
        RsConfig::from_overhead_percent(overhead).unwrap_or(RsConfig::STANDARD_255_223)
    };

    let dict = load_or_train_dict(dict_path.as_deref());
    let input = fs::read(&in_path).unwrap_or_else(|e| {
        eprintln!("Failed to read {in_path}: {e}");
        process::exit(1);
    });

    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut salt);
    fill_random(&mut nonce);

    let t0 = Instant::now();
    let frame = pack_frame(
        &dict,
        &input,
        pass.as_bytes(),
        &salt,
        &nonce,
        series_id,
        chunk_idx,
        total_chunks,
        0,
        kdf,
        rs_cfg,
    )
    .unwrap_or_else(|e| {
        eprintln!("Pack failed: {e}");
        process::exit(1);
    });
    let elapsed = t0.elapsed();

    if let Some(parent) = PathBuf::from(&out_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(&out_path, &frame).unwrap_or_else(|e| {
        eprintln!("Failed to write {out_path}: {e}");
        process::exit(1);
    });

    println!(
        "Packed {} ({} B) -> {} ({} B, RS nsym={}) in {:.2} ms",
        in_path,
        input.len(),
        out_path,
        frame.len(),
        rs_cfg.nsym,
        elapsed.as_secs_f64() * 1000.0
    );
}

fn cmd_unpack(args: &[String]) {
    let in_path = parse_flag(args, "--in").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    let out_path = parse_flag(args, "--out").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    let pass = parse_flag(args, "--pass").unwrap_or_else(|| {
        print_usage();
        process::exit(1);
    });
    let dict_path = parse_flag(args, "--dict");
    let overhead: u8 = parse_flag(args, "--overhead")
        .and_then(|s| s.parse().ok())
        .unwrap_or(14);
    let kdf = if has_flag(args, "--fast-kdf") {
        KdfProfile::FastTest
    } else {
        KdfProfile::Production
    };
    let rs_cfg = if overhead == 14 {
        RsConfig::STANDARD_255_223
    } else {
        RsConfig::from_overhead_percent(overhead).unwrap_or(RsConfig::STANDARD_255_223)
    };

    let dict = load_or_train_dict(dict_path.as_deref());
    let frame = fs::read(&in_path).unwrap_or_else(|e| {
        eprintln!("Failed to read {in_path}: {e}");
        process::exit(1);
    });

    let t0 = Instant::now();
    let decoded = unpack_frame(&dict, &frame, pass.as_bytes(), kdf, rs_cfg, &[]).unwrap_or_else(
        |e| {
            eprintln!("Unpack failed: {e}");
            process::exit(1);
        },
    );
    let elapsed = t0.elapsed();

    fs::write(&out_path, &decoded.plaintext).unwrap_or_else(|e| {
        eprintln!("Failed to write {out_path}: {e}");
        process::exit(1);
    });

    println!(
        "Unpacked {} ({} B) -> {} ({} B) | Series={} Chunk={}/{} | RS fixed={} symbols | {:.2} ms",
        in_path,
        frame.len(),
        out_path,
        decoded.plaintext.len(),
        decoded.header.series_id,
        decoded.header.chunk_idx + 1,
        decoded.header.total_chunks,
        decoded.rs_corrected_symbols,
        elapsed.as_secs_f64() * 1000.0
    );
}

fn cmd_bench(args: &[String]) {
    let overhead: u8 = parse_flag(args, "--overhead")
        .and_then(|s| s.parse().ok())
        .unwrap_or(14);
    let rs_cfg = if overhead == 14 {
        RsConfig::STANDARD_255_223
    } else {
        RsConfig::from_overhead_percent(overhead).unwrap_or(RsConfig::STANDARD_255_223)
    };
    let kdf = if has_flag(args, "--fast-kdf") {
        KdfProfile::FastTest
    } else {
        KdfProfile::Production
    };

    let t_train = Instant::now();
    let dict = StaticDict::train(TRAINING_CORPUS, DEFAULT_BPE_COUNT).expect("train dict");
    let dict_bytes = dict.to_bytes().expect("serialize dict");
    let train_ms = t_train.elapsed().as_secs_f64() * 1000.0;

    println!(
        "Manna Core Codec Benchmark (dict_v1.bin = {} B, RS(255,{}) t={}, KDF={:?})",
        dict_bytes.len(),
        rs_cfg.max_data_per_block(),
        rs_cfg.max_errors_per_block(),
        kdf
    );
    println!("Dictionary training time: {:.2} ms\n", train_ms);

    let full_text = format!("{}\n{}", BENCH_FIXTURE_10KB, TRAINING_CORPUS);
    let cases: [(&str, usize); 5] = [
        ("Snippet 100 B", 100),
        ("Paragraph 1 KB", 1024),
        ("Study 4 KB", 4096),
        ("Romans8 >=10KB", BENCH_FIXTURE_10KB.len()),
        ("Combined 16 KB", 16384),
    ];

    println!(
        "{:<16} | {:>8} | {:>10} | {:>9} | {:>10} | {:>10} | {:>10}",
        "Fixture", "Raw (B)", "Comp (B)", "Reduction", "Wire (B)", "Enc (ms)", "Dec (ms)"
    );
    println!("{}", "-".repeat(88));

    let salt = [0x42u8; SALT_LEN];
    let nonce = [0x24u8; NONCE_LEN];
    let key = derive_key(b"benchmark-passphrase", &salt, kdf).unwrap();

    for (label, target_len) in cases {
        let mut end = target_len.min(full_text.len());
        while !full_text.is_char_boundary(end) {
            end -= 1;
        }
        let raw = if label.starts_with("Romans8") {
            BENCH_FIXTURE_10KB.as_bytes()
        } else {
            full_text[..end].as_bytes()
        };

        let t_enc = Instant::now();
        let comp = compress(&dict, raw).unwrap();
        let frame = pack_frame_with_key(&dict, raw, &key, &salt, &nonce, 1, 0, 1, 0, rs_cfg).unwrap();
        let enc_ms = t_enc.elapsed().as_secs_f64() * 1000.0;

        // Inject half of `t` errors in block 0 to exercise RS decode path too.
        let mut noisy = frame.clone();
        let num_blocks = noisy.len().div_ceil(255);
        for k in 0..(rs_cfg.max_errors_per_block() / 2) {
            noisy[k * num_blocks] ^= 0x55;
        }

        let t_dec = Instant::now();
        let decoded = unpack_frame_with_key(&dict, &noisy, &key, rs_cfg, &[]).unwrap();
        let dec_ms = t_dec.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(decoded.plaintext, raw);
        let decomp_check = decompress(&dict, &comp, 128 * 1024).unwrap();
        assert_eq!(decomp_check, raw);

        let reduction = (1.0 - (comp.len() as f64 / raw.len() as f64)) * 100.0;
        println!(
            "{:<16} | {:>8} | {:>10} | {:>8.2}% | {:>10} | {:>10.3} | {:>10.3}",
            label,
            raw.len(),
            comp.len(),
            reduction,
            frame.len(),
            enc_ms,
            dec_ms
        );
    }

    // Wrong-key Poly1305 rejection benchmark
    let wrong_key = derive_key(b"wrong-key", &salt, kdf).unwrap();
    let probe_frame = pack_frame_with_key(
        &dict,
        BENCH_FIXTURE_10KB.as_bytes(),
        &key,
        &salt,
        &nonce,
        1,
        0,
        1,
        0,
        rs_cfg,
    )
    .unwrap();
    let t_rej = Instant::now();
    let err = unpack_frame_with_key(&dict, &probe_frame, &wrong_key, rs_cfg, &[]).unwrap_err();
    let rej_ms = t_rej.elapsed().as_secs_f64() * 1000.0;
    println!("\nWrong-key rejection ({err}) latency: {rej_ms:.3} ms");

    // Token breakdown for Romans 8 >=10KB fixture
    let toks = manna_core::tokenizer::tokenize(&dict, BENCH_FIXTURE_10KB.as_bytes());
    let (mut n_byte, mut n_cit, mut n_macro, mut n_s1, mut n_s2) = (0usize, 0, 0, 0, 0);
    let (mut b_byte, mut b_cit, mut b_macro, mut b_s1, mut b_s2) = (0usize, 0, 0, 0, 0);
    for t in &toks {
        let sym = t.symbol_id();
        let bits = dict.huffman.get_code(sym).map(|(_, l)| l as usize).unwrap_or(0);
        if sym < 256 {
            n_byte += 1;
            b_byte += bits;
        } else if (257..=262).contains(&sym) {
            n_cit += 1;
            b_cit += bits + 24;
        } else if (264..512).contains(&sym) {
            n_macro += 1;
            b_macro += bits;
        } else if (sym as usize) < 512 + dict.stage1_count {
            n_s1 += 1;
            b_s1 += bits;
        } else {
            n_s2 += 1;
            b_s2 += bits;
        }
    }
    println!(
        "\nToken Breakdown (10,393 B -> {} tokens):\n  Bytes:    {:>4} toks ({:>5} bits)\n  CitMacro: {:>4} toks ({:>5} bits)\n  Phrases:  {:>4} toks ({:>5} bits)\n  Stage1:   {:>4} toks ({:>5} bits)\n  Stage2:   {:>4} toks ({:>5} bits)",
        toks.len(),
        n_byte, b_byte,
        n_cit, b_cit,
        n_macro, b_macro,
        n_s1, b_s1,
        n_s2, b_s2
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    match args[0].as_str() {
        "train-dict" => cmd_train_dict(&args[1..]),
        "pack" => cmd_pack(&args[1..]),
        "unpack" => cmd_unpack(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "new-key" => {
            let mut random = [0u8; 64];
            fill_random(&mut random);
            println!("{}", manna_core::passphrase::generate_key(&random).expect("64 random bytes always yield a key"));
        }
        _ => {
            print_usage();
            process::exit(1);
        }
    }
}
