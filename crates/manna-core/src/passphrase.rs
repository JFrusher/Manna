//! Sync keys: five or more distinct words from the EFF large wordlist
//! (CC BY 3.0, https://www.eff.org/dice), minus words the bundle scan rejects.
//! log2(7773) ≈ 12.9 bits per word, so five generated words give ≈ 64 bits.

const WORDS: &str = include_str!("words.txt");

pub const MIN_WORDS: usize = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Not lowercase words separated by single spaces, or a word is not on the list.
    NotWords,
    TooFewWords,
    RepeatedWord,
    /// The caller's random bytes ran out before enough distinct words were drawn.
    NeedMoreRandom,
}

fn word_count() -> usize {
    WORDS.lines().count()
}

/// Accepts only the canonical form: listed lowercase words joined by single spaces.
pub fn check_key(key: &[u8]) -> Result<(), KeyError> {
    let key = core::str::from_utf8(key).map_err(|_| KeyError::NotWords)?;
    let words: alloc::vec::Vec<&str> = key.split(' ').collect();
    if !words.iter().all(|w| WORDS.lines().any(|l| l == *w)) {
        return Err(KeyError::NotWords);
    }
    if words.len() < MIN_WORDS {
        return Err(KeyError::TooFewWords);
    }
    if (1..words.len()).any(|i| words[..i].contains(&words[i])) {
        return Err(KeyError::RepeatedWord);
    }
    Ok(())
}

/// Draws `MIN_WORDS` distinct words using `random` as little-endian u32s,
/// with rejection sampling so every word is equally likely.
pub fn generate_key(random: &[u8]) -> Result<alloc::string::String, KeyError> {
    let n = word_count() as u32;
    let limit = u32::MAX - u32::MAX % n;
    let mut picked: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
    for c in random.chunks_exact(4) {
        let r = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        if r >= limit {
            continue;
        }
        let w = WORDS.lines().nth((r % n) as usize).unwrap();
        if !picked.contains(&w) {
            picked.push(w);
        }
        if picked.len() == MIN_WORDS {
            return Ok(picked.join(" "));
        }
    }
    Err(KeyError::NeedMoreRandom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_words_clear_sixty_bits() {
        assert_eq!(word_count(), 7773);
        assert!(MIN_WORDS as f64 * (word_count() as f64).log2() >= 60.0);
    }

    #[test]
    fn weak_keys_are_refused() {
        assert_eq!(check_key(b""), Err(KeyError::NotWords));
        assert_eq!(check_key(b"a"), Err(KeyError::NotWords));
        assert_eq!(check_key(b"correct horse battery staple"), Err(KeyError::NotWords));  // "horse" is not listed
        assert_eq!(check_key(b"abacus abdomen abdominal"), Err(KeyError::TooFewWords));
        assert_eq!(check_key(b"abacus abacus abdomen abdominal abide"), Err(KeyError::RepeatedWord));
        assert_eq!(check_key(b"Abacus abdomen abdominal abide abiding"), Err(KeyError::NotWords));
        assert_eq!(check_key(b"abacus  abdomen abdominal abide abiding"), Err(KeyError::NotWords));
        assert_eq!(check_key(b"P@ssw0rd-2024-long-enough!"), Err(KeyError::NotWords));
    }

    #[test]
    fn generated_keys_pass_and_differ() {
        let a = generate_key(&(0..64u8).collect::<alloc::vec::Vec<_>>()).unwrap();
        let b = generate_key(&(0..64u8).map(|i| i.wrapping_mul(97)).collect::<alloc::vec::Vec<_>>()).unwrap();
        assert_eq!(check_key(a.as_bytes()), Ok(()));
        assert_eq!(check_key(b.as_bytes()), Ok(()));
        assert_ne!(a, b);
        assert_eq!(generate_key(&[0u8; 64]), Err(KeyError::NeedMoreRandom));
    }
}
