//! A value that was measured, or the reason it could not be.
//!
//! RAGEFLOW never fills a gap with a guess: anything it cannot read reliably
//! is reported as `{"unavailable": "<reason>"}`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Measured<T> {
    Value(T),
    Unavailable(String),
}

impl<T> Measured<T> {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Measured::Unavailable(reason.into())
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Measured::Value(v) => Some(v),
            Measured::Unavailable(_) => None,
        }
    }

    pub fn from_result<E: std::fmt::Display>(r: Result<T, E>) -> Self {
        match r {
            Ok(v) => Measured::Value(v),
            Err(e) => Measured::Unavailable(e.to_string()),
        }
    }
}

impl<T: std::fmt::Display> Measured<T> {
    /// Text for people: the value, or "unavailable (reason)".
    pub fn show(&self) -> String {
        match self {
            Measured::Value(v) => v.to_string(),
            Measured::Unavailable(r) => format!("unavailable ({r})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_both_forms() {
        let v: Measured<u32> = Measured::Value(5);
        assert_eq!(serde_json::to_string(&v).unwrap(), r#"{"value":5}"#);
        let u: Measured<u32> = Measured::unavailable("no DXGI");
        assert_eq!(serde_json::to_string(&u).unwrap(), r#"{"unavailable":"no DXGI"}"#);
        assert_eq!(u.show(), "unavailable (no DXGI)");
        assert_eq!(v.value(), Some(&5));
    }
}
