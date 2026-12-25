//! Bridge record v1: what a LAN announcer needs to advertise the remote
//! Homebridge as `_hap._tcp`. Mirrors `bridge-record.schema.json`.

use std::collections::BTreeMap;
use std::fmt;
use std::net::Ipv4Addr;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const SCHEMA_VERSION: u64 = 1;

const TOP_KEYS: [&str; 6] = [
    "schema_version",
    "instance_name",
    "hostname",
    "addresses",
    "port",
    "txt",
];

pub const REQUIRED_TXT: [&str; 9] = ["c#", "ff", "id", "md", "pv", "s#", "sf", "ci", "sh"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub schema_version: u64,
    pub instance_name: String,
    pub hostname: String,
    pub addresses: Vec<Ipv4Addr>,
    pub port: u16,
    pub txt: BTreeMap<String, String>,
}

impl Record {
    /// Parses and validates; on failure returns every problem found.
    pub fn from_json(json: &str) -> Result<Self, Vec<String>> {
        check_no_duplicate_keys(json).map_err(|e| vec![e])?;
        let value: Value = serde_json::from_str(json).map_err(|e| vec![e.to_string()])?;
        let errs = validate(&value);
        if !errs.is_empty() {
            return Err(errs);
        }
        serde_json::from_value(value).map_err(|e| vec![e.to_string()])
    }

    /// Pretty JSON with a trailing newline. Key order is stable.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("record always serializes");
        s.push('\n');
        s
    }

    /// Re-checks a record built in code against the contract.
    pub fn validate(&self) -> Vec<String> {
        validate(&serde_json::to_value(self).expect("record always serializes"))
    }
}

/// Contract checks on an already-parsed JSON value.
pub fn validate(record: &Value) -> Vec<String> {
    let Some(obj) = record.as_object() else {
        return vec!["record must be an object".into()];
    };
    let mut errs = Vec::new();
    let missing: Vec<_> = TOP_KEYS.iter().filter(|k| !obj.contains_key(**k)).collect();
    let mut extra: Vec<_> = obj
        .keys()
        .filter(|k| !TOP_KEYS.contains(&k.as_str()))
        .collect();
    extra.sort();
    let mut missing_sorted = missing.clone();
    missing_sorted.sort();
    errs.extend(missing_sorted.iter().map(|k| format!("missing key: {k}")));
    errs.extend(extra.iter().map(|k| format!("unknown key: {k}")));
    if !missing.is_empty() {
        return errs;
    }

    if obj["schema_version"].as_u64() != Some(SCHEMA_VERSION) {
        errs.push("schema_version must be 1".into());
    }
    match obj["instance_name"].as_str() {
        Some(n) if (1..=63).contains(&n.chars().count()) => {}
        _ => errs.push("instance_name must be a string of 1-63 characters".into()),
    }
    if !obj["hostname"].as_str().is_some_and(is_dns_label) {
        errs.push("hostname must be a single DNS label".into());
    }

    match obj["addresses"].as_array() {
        Some(addrs) if !addrs.is_empty() => {
            for a in addrs {
                if !a.as_str().is_some_and(|s| s.parse::<Ipv4Addr>().is_ok()) {
                    errs.push(format!("not an IPv4 address: {a}"));
                }
            }
        }
        _ => errs.push("addresses must be a non-empty list".into()),
    }

    if !obj["port"]
        .as_u64()
        .is_some_and(|p| (1..=65535).contains(&p))
    {
        errs.push("port must be an integer 1-65535".into());
    }

    let Some(txt) = obj["txt"].as_object() else {
        errs.push("txt must be an object".into());
        return errs;
    };
    for (k, v) in txt {
        if !v.is_string() {
            errs.push(format!("txt[{k}] must be a string"));
        }
    }
    for key in REQUIRED_TXT {
        match txt.get(key) {
            None => errs.push(format!("txt missing key: {key}")),
            Some(Value::String(v)) if !txt_value_ok(key, v) => {
                errs.push(format!("txt[{key}] has invalid value {v:?}"));
            }
            Some(_) => {}
        }
    }
    errs
}

fn is_dns_label(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=63).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn txt_value_ok(key: &str, v: &str) -> bool {
    match key {
        "c#" => digits(v) && !v.starts_with('0'),
        "ff" | "s#" | "ci" => digits(v),
        "id" => {
            v.len() == 17
                && v.split(':').count() == 6
                && v.split(':').all(|p| {
                    p.len() == 2
                        && p.bytes()
                            .all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c))
                })
        }
        "md" => !v.is_empty() && !v.contains('\n'),
        "pv" => v
            .split_once('.')
            .is_some_and(|(a, b)| digits(a) && digits(b)),
        "sf" => v == "0" || v == "1",
        "sh" => {
            v.len() == 8
                && v.ends_with("==")
                && v[..6]
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/')
        }
        _ => true,
    }
}

/// serde_json keeps the last of duplicate keys; the contract rejects them.
fn check_no_duplicate_keys(json: &str) -> Result<(), String> {
    struct Any;
    impl<'de> DeserializeSeed<'de> for Any {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_any(self)
        }
    }
    impl<'de> Visitor<'de> for Any {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_bool<E>(self, _: bool) -> Result<(), E> {
            Ok(())
        }
        fn visit_i64<E>(self, _: i64) -> Result<(), E> {
            Ok(())
        }
        fn visit_u64<E>(self, _: u64) -> Result<(), E> {
            Ok(())
        }
        fn visit_f64<E>(self, _: f64) -> Result<(), E> {
            Ok(())
        }
        fn visit_str<E>(self, _: &str) -> Result<(), E> {
            Ok(())
        }
        fn visit_unit<E>(self) -> Result<(), E> {
            Ok(())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            while seq.next_element_seed(Any)?.is_some() {}
            Ok(())
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let mut seen = std::collections::BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !seen.insert(key.clone()) {
                    return Err(de::Error::custom(format!("duplicate keys: [{key:?}]")));
                }
                map.next_value_seed(Any)?;
            }
            Ok(())
        }
    }
    let mut de = serde_json::Deserializer::from_str(json);
    Any.deserialize(&mut de).map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = include_str!("../examples/valid-unpaired.json");

    fn with(edit: impl FnOnce(&mut Value)) -> Vec<String> {
        let mut v: Value = serde_json::from_str(VALID).unwrap();
        edit(&mut v);
        match Record::from_json(&v.to_string()) {
            Ok(_) => vec![],
            Err(e) => e,
        }
    }

    #[test]
    fn schema_file_is_json() {
        let s: Value = serde_json::from_str(include_str!("../bridge-record.schema.json")).unwrap();
        assert_eq!(s["properties"]["schema_version"]["const"], 1);
    }

    #[test]
    fn valid_round_trips() {
        let r = Record::from_json(VALID).unwrap();
        assert!(r.validate().is_empty());
        assert_eq!(Record::from_json(&r.to_json()).unwrap(), r);
    }

    #[test]
    fn rejects_loose_types_and_values() {
        assert!(!with(|v| v["schema_version"] = true.into()).is_empty());
        assert!(!with(|v| v["schema_version"] = 2.into()).is_empty());
        assert!(!with(|v| v["port"] = 51826.5.into()).is_empty());
        assert!(!with(|v| v["port"] = 0.into()).is_empty());
        assert!(!with(|v| v["addresses"] = serde_json::json!([3405803786u64])).is_empty());
        assert!(!with(|v| v["addresses"] = serde_json::json!([])).is_empty());
        assert!(!with(|v| v["addresses"] = serde_json::json!(["01.2.3.4"])).is_empty());
        assert!(!with(|v| v["hostname"] = "a.b".into()).is_empty());
        assert!(!with(|v| v["hostname"] = "-a".into()).is_empty());
        assert!(!with(|v| v["hostname"] = "host\n".into()).is_empty());
        assert!(!with(|v| v["instance_name"] = "".into()).is_empty());
        assert!(!with(|v| v["instance_name"] = "x".repeat(64).into()).is_empty());
        assert!(!with(|v| v["extra"] = 1.into()).is_empty());
    }

    #[test]
    fn txt_rules() {
        let bad = [
            ("c#", "0"),
            ("c#", "4\n"),
            ("id", "0e:5f:66:56:a3:ba"),
            ("id", "0E:5F:66:56:A3"),
            ("md", ""),
            ("pv", "1"),
            ("sf", "2"),
            ("sh", "3E6uBw="),
            ("sh", "3E6u-w=="),
        ];
        for (k, val) in bad {
            assert!(
                !with(|v| v["txt"][k] = val.into()).is_empty(),
                "{k}={val:?}"
            );
        }
        assert!(!with(|v| v["txt"]["extra"] = 1.into()).is_empty());
        assert!(with(|v| v["txt"]["extra"] = "ok".into()).is_empty());
        assert!(
            !with(|v| {
                v["txt"].as_object_mut().unwrap().remove("sh");
            })
            .is_empty()
        );
    }

    #[test]
    fn rejects_duplicate_keys_at_any_depth() {
        let top = VALID.replacen("\"port\"", "\"port\": 1, \"port\"", 1);
        let nested = VALID.replacen("\"ff\"", "\"ff\": \"0\", \"ff\"", 1);
        assert!(Record::from_json(&top).unwrap_err()[0].contains("duplicate"));
        assert!(Record::from_json(&nested).unwrap_err()[0].contains("duplicate"));
    }
}
