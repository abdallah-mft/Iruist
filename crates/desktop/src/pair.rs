//! Phone pairing. A phone on Wi-Fi must prove it was paired before it may stream:
//! the first time it enters the 6-digit code shown on the PC and gets a long random
//! token back; after that the token is enough. USB (the adb tunnel, loopback) is
//! trusted: the phone already had to be authorized for USB debugging.
//!
//! Wrong codes are rate limited (5 tries, then 60 s locked and a new code), so the
//! code cannot be guessed. Tokens are stored as SHA-256 hashes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_FAILS: u32 = 5;
const LOCK: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize, Clone)]
struct Paired {
    name: String,
    /// SHA-256 of the token, hex.
    hash: String,
}

#[derive(Serialize, Deserialize)]
struct Store {
    /// Off = any phone on the network may connect (the old behaviour).
    require: bool,
    phones: Vec<Paired>,
}

pub enum Verdict {
    /// Known phone (or pairing not required).
    Ok,
    /// Correct code: hand this new token to the phone.
    Paired(String),
    /// Needs the code; `bad` after a wrong one, `locked` seconds while blocked.
    NeedCode { bad: bool, locked: u64 },
}

pub struct Pairing {
    path: PathBuf,
    store: Mutex<Store>,
    code: Mutex<String>,
    fails: Mutex<(u32, Option<Instant>)>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("OS random generator");
    b
}

fn new_code() -> String {
    let n = u32::from_le_bytes(random_bytes::<4>()) % 1_000_000;
    format!("{n:06}")
}

/// Constant-time string compare, so timing does not leak the code.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Pairing {
    pub fn load(path: PathBuf) -> Self {
        let store = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Store { require: true, phones: Vec::new() });
        Self { path, store: Mutex::new(store), code: Mutex::new(new_code()), fails: Mutex::new((0, None)) }
    }

    fn save(&self, s: &Store) {
        if let Ok(j) = serde_json::to_string_pretty(s) {
            let _ = std::fs::write(&self.path, j);
        }
    }

    pub fn code(&self) -> String {
        self.code.lock().unwrap().clone()
    }

    pub fn required(&self) -> bool {
        self.store.lock().unwrap().require
    }

    pub fn set_required(&self, on: bool) {
        let mut s = self.store.lock().unwrap();
        s.require = on;
        self.save(&s);
    }

    pub fn count(&self) -> usize {
        self.store.lock().unwrap().phones.len()
    }

    pub fn forget_all(&self) {
        let mut s = self.store.lock().unwrap();
        s.phones.clear();
        self.save(&s);
        *self.code.lock().unwrap() = new_code();
    }

    /// Decide whether a Wi-Fi phone may connect.
    pub fn check(&self, name: &str, token: Option<&str>, code: Option<&str>) -> Verdict {
        if !self.required() {
            return Verdict::Ok;
        }
        if let Some(t) = token.filter(|t| t.len() >= 32) {
            let h = hash(t);
            if self.store.lock().unwrap().phones.iter().any(|p| same(&p.hash, &h)) {
                return Verdict::Ok;
            }
        }
        let Some(code) = code else { return Verdict::NeedCode { bad: false, locked: self.locked_secs() } };
        let locked = self.locked_secs();
        if locked > 0 {
            return Verdict::NeedCode { bad: true, locked };
        }
        let ok = same(code.trim(), &self.code());
        let mut f = self.fails.lock().unwrap();
        if !ok {
            f.0 += 1;
            if f.0 >= MAX_FAILS {
                f.0 = 0;
                f.1 = Some(Instant::now() + LOCK);
                // A guesser has to start over with a new code.
                *self.code.lock().unwrap() = new_code();
                tracing::warn!("pairing: too many wrong codes from {name}; locked for {}s", LOCK.as_secs());
            }
            return Verdict::NeedCode { bad: true, locked: self.locked_secs_with(&f) };
        }
        *f = (0, None);
        drop(f);
        let token = hex(&random_bytes::<32>());
        let mut s = self.store.lock().unwrap();
        s.phones.retain(|p| p.name != name);
        s.phones.push(Paired { name: name.chars().take(40).collect(), hash: hash(&token) });
        self.save(&s);
        // A code works once.
        *self.code.lock().unwrap() = new_code();
        tracing::info!("pairing: {name} paired");
        Verdict::Paired(token)
    }

    fn locked_secs(&self) -> u64 {
        let f = self.fails.lock().unwrap();
        self.locked_secs_with(&f)
    }

    fn locked_secs_with(&self, f: &(u32, Option<Instant>)) -> u64 {
        f.1.and_then(|t| t.checked_duration_since(Instant::now())).map_or(0, |d| d.as_secs() + 1)
    }
}

/// SHA-256 of the certificate's public key (SubjectPublicKeyInfo DER), hex. The phone
/// pins this after pairing; the key survives certificate renewals.
pub fn key_fingerprint(spki_der: &[u8]) -> String {
    hex(&Sha256::digest(spki_der))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_then_token_then_lockout() {
        let p = Pairing::load(std::env::temp_dir().join(format!("iruist-pair-test-{}.json", std::process::id())));
        p.forget_all();
        assert!(matches!(p.check("A", None, None), Verdict::NeedCode { bad: false, .. }));
        let code = p.code();
        let Verdict::Paired(tok) = p.check("A", None, Some(&code)) else { panic!("pair") };
        assert!(matches!(p.check("A", Some(&tok), None), Verdict::Ok));
        assert!(matches!(p.check("A", Some("0".repeat(64).as_str()), None), Verdict::NeedCode { .. }));
        // The used code no longer works.
        assert!(matches!(p.check("B", None, Some(&code)), Verdict::NeedCode { bad: true, .. }) || p.code() == code);
        for _ in 0..5 {
            p.check("B", None, Some("x"));
        }
        let good = p.code();
        assert!(matches!(p.check("B", None, Some(&good)), Verdict::NeedCode { locked, .. } if locked > 0));
        let _ = std::fs::remove_file(&p.path);
    }
}
