//! Stable identifiers and change-detection hashes.
//!
//! Both functions intentionally reproduce the formulas of the original Python
//! pipeline so documents written before the Rust migration keep their IDs.

use md5::Md5;
use sha2::{Digest, Sha256};

/// Firestore document ID derived from the listing's canonical source URL.
pub fn doc_id_from_url(url: &str) -> String {
    hex::encode(Md5::digest(url.as_bytes()))
}

/// Hash of the fields whose change means "the seller edited the ad".
pub fn content_hash(title: &str, price_lkr: Option<i64>, mileage_km: Option<i64>) -> String {
    let fmt = |v: Option<i64>| match v {
        Some(0) | None => String::new(),
        Some(n) => n.to_string(),
    };
    let raw = format!("{title}{}{}", fmt(price_lkr), fmt(mileage_km));
    hex::encode(Sha256::digest(raw.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_id_matches_python_md5() {
        // hashlib.md5(b"https://ikman.lk/en/ad/x").hexdigest()
        assert_eq!(
            doc_id_from_url("https://ikman.lk/en/ad/x"),
            "8e7fe7a55b59bc54f08f372fedb8e365"
        );
        assert_eq!(doc_id_from_url("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn content_hash_matches_python_formula() {
        // hashlib.sha256(("Hilux" + "100" + "").encode()).hexdigest()
        let expected = hex::encode(Sha256::digest(b"Hilux100"));
        assert_eq!(content_hash("Hilux", Some(100), None), expected);
        assert_ne!(
            content_hash("Hilux", Some(100), None),
            content_hash("Hilux", Some(101), None)
        );
    }
}
