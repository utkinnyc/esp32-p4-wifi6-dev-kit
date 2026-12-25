//! Builds the bridge record from Homebridge's storage directory. Each value
//! follows HAP-NodeJS and Homebridge; see README.md for the source of each.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bridge_record::{Record, SCHEMA_VERSION};
use serde_json::{Map, Value};
use sha2::{Digest, Sha512};

const DEFAULT_NAME: &str = "Homebridge";
const DEFAULT_MODEL: &str = "homebridge";
const CATEGORY_OTHER: u64 = 1;

/// The inputs that Homebridge's files don't hold.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub hostname: Option<String>,
    pub addresses: Option<String>,
}

impl Env {
    pub fn from_process() -> Self {
        Env {
            hostname: std::env::var("RECORD_HOSTNAME").ok(),
            addresses: std::env::var("RECORD_ADDRESSES").ok(),
        }
    }
}

pub fn setup_hash(setup_id: &str, username: &str) -> String {
    let digest = Sha512::digest(format!("{setup_id}{}", username.to_uppercase()));
    STANDARD.encode(&digest[..4])
}

pub fn instance_name(name: &str, username: &str, add_identifying_material: bool) -> String {
    if !add_identifying_material {
        return name.to_string();
    }
    let d = Sha512::digest(username);
    format!("{name} {:02X}{:02X}", d[0], d[1])
}

fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let text = fs::read_to_string(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => format!("{}: not found", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(format!("{}: must hold a JSON object", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// A missing, null or empty-string value means "use the default", as `||` does in Homebridge.
fn string_or<'a>(v: Option<&'a Value>, default: &'a str, what: &str) -> Result<&'a str, String> {
    match v {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(s)) if s.is_empty() => Ok(default),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(format!("config.json: {what} must be a string")),
    }
}

/// As Homebridge's `parsePort`: an integer 1-65535, or a string of digits.
fn parse_port(v: Option<&Value>) -> Option<u16> {
    let n = match v? {
        Value::String(s) => s.trim().parse::<u64>().ok()?,
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.fract() == 0.0 && *f >= 0.0)
                .map(|f| f as u64)
        })?,
        _ => return None,
    };
    u16::try_from(n).ok().filter(|p| *p >= 1)
}

fn is_mac(s: &str) -> bool {
    s.len() == 17
        && s.split(':').count() == 6
        && s.split(':')
            .all(|p| p.len() == 2 && p.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn is_hex_key(v: Option<&Value>, nbytes: usize) -> bool {
    v.and_then(Value::as_str)
        .is_some_and(|s| s.len() == 2 * nbytes && s.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `|| default` for an integer field of AccessoryInfo.
fn uint_or(v: Option<&Value>, default: u64, path: &Path, key: &str) -> Result<u64, String> {
    match v {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(0) => Ok(default),
            Some(n) => Ok(n),
            None => Err(format!(
                "{}: {key} must be a non-negative integer",
                path.display()
            )),
        },
        Some(_) => Err(format!(
            "{}: {key} must be a non-negative integer",
            path.display()
        )),
    }
}

pub fn build(storage: &Path, env: &Env) -> Result<Record, String> {
    let config = read_object(&storage.join("config.json"))?;
    let empty = Map::new();
    let bridge = match config.get("bridge") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(b)) => b,
        Some(_) => return Err("config.json: bridge must be an object".into()),
    };

    let name = string_or(bridge.get("name"), DEFAULT_NAME, "bridge.name")?;
    let username = bridge
        .get("username")
        .and_then(Value::as_str)
        .map(str::to_uppercase)
        .filter(|u| is_mac(u))
        .ok_or("config.json: bridge.username must look like XX:XX:XX:XX:XX:XX")?;
    let port = parse_port(bridge.get("port"))
        .ok_or("config.json: bridge.port must be a fixed port 1-65535")?;
    let model = string_or(bridge.get("model"), DEFAULT_MODEL, "bridge.model")?;
    let add_material = !bridge
        .get("hap")
        .and_then(Value::as_object)
        .is_some_and(|hap| truthy(hap.get("disableIdentifyingMaterial")));

    let info_path = storage
        .join("persist")
        .join(format!("AccessoryInfo.{}.json", username.replace(':', "")));
    let info = read_object(&info_path)?;
    // HAP-NodeJS discards a file without valid keys and starts a new, unpaired identity.
    if !(is_hex_key(info.get("signSk"), 64) && is_hex_key(info.get("signPk"), 32)) {
        return Err(format!(
            "{}: signSk/signPk missing or malformed",
            info_path.display()
        ));
    }

    let setup_id = match bridge.get("setupID").and_then(Value::as_str) {
        Some(s) if s.encode_utf16().count() == 4 => s,
        _ => match info.get("setupID") {
            Some(Value::String(s)) if !s.is_empty() => s.as_str(),
            _ => {
                return Err(format!(
                    "{}: no setupID yet (start Homebridge once)",
                    info_path.display()
                ));
            }
        },
    };

    let config_version =
        match uint_or(info.get("configVersion"), 1, &info_path, "configVersion")? % 0x10000 {
            0 => 1,
            n => n,
        };
    let category = uint_or(info.get("category"), CATEGORY_OTHER, &info_path, "category")?;
    let paired = match info.get("pairedClients") {
        None | Some(Value::Null) => false,
        Some(Value::Object(m)) => !m.is_empty(),
        Some(_) => {
            return Err(format!(
                "{}: pairedClients must be an object",
                info_path.display()
            ));
        }
    };

    let hostname = env
        .hostname
        .clone()
        .filter(|h| !h.is_empty())
        .ok_or("RECORD_HOSTNAME is not set")?;
    let addresses = env
        .addresses
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| {
            a.parse::<Ipv4Addr>()
                .map_err(|_| format!("RECORD_ADDRESSES: not an IPv4 address: {a:?}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if addresses.is_empty() {
        return Err("RECORD_ADDRESSES is not set".into());
    }

    let txt = [
        ("c#", config_version.to_string()),
        ("ff", "0".into()),
        ("id", username.clone()),
        ("md", model.into()),
        ("pv", "1.1".into()),
        ("s#", "1".into()),
        ("sf", if paired { "0" } else { "1" }.into()),
        ("ci", category.to_string()),
        ("sh", setup_hash(setup_id, &username)),
    ];
    Ok(Record {
        schema_version: SCHEMA_VERSION,
        instance_name: instance_name(name, &username, add_material),
        hostname,
        addresses,
        port,
        txt: txt
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<BTreeMap<_, _>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, edit_json, fixture};

    fn env() -> Env {
        Env {
            hostname: Some("homebridge-vps".into()),
            addresses: Some("203.0.113.10, 198.51.100.7".into()),
        }
    }

    fn expected(name: &str) -> Record {
        let path = fixture("expected").join(format!("{name}.json"));
        Record::from_json(&fs::read_to_string(path).unwrap()).unwrap()
    }

    const INFO: &str = "persist/AccessoryInfo.E1911A7085AA.json";

    fn err(storage: &Path) -> String {
        build(storage, &env()).unwrap_err()
    }

    #[test]
    fn setup_hash_matches_apple_homekit_adk_vectors() {
        // apple/HomeKitADK Tests/HAPAccessorySetupGetSetupHashTest.c, given there as hex.
        for (setup_id, device_id, hex) in [
            ("7OSX", "E1:91:1A:70:85:AA", [0xC9, 0xFE, 0x1B, 0xCF]),
            ("7OSX", "C8:D8:58:C6:63:F5", [0xEF, 0x5D, 0x8E, 0x9B]),
        ] {
            assert_eq!(setup_hash(setup_id, device_id), STANDARD.encode(hex));
        }
    }

    #[test]
    fn setup_hash_uppercases_username() {
        assert_eq!(setup_hash("7OSX", "e1:91:1a:70:85:aa"), "yf4bzw==");
    }

    #[test]
    fn instance_name_adds_identifying_material() {
        // Expected values computed with Node.js running Accessory.publish's expression.
        assert_eq!(
            instance_name("Homebridge", "E1:91:1A:70:85:AA", true),
            "Homebridge CB36"
        );
        assert_eq!(
            instance_name("VPS Bridge", "C8:D8:58:C6:63:F5", true),
            "VPS Bridge 1296"
        );
        assert_eq!(
            instance_name("Homebridge", "E1:91:1A:70:85:AA", false),
            "Homebridge"
        );
    }

    #[test]
    fn unpaired() {
        assert_eq!(
            build(&fixture("unpaired"), &env()).unwrap(),
            expected("unpaired")
        );
    }

    #[test]
    fn paired_with_config_setup_id_lowercase_username_and_string_port() {
        assert_eq!(
            build(&fixture("paired"), &env()).unwrap(),
            expected("paired")
        );
    }

    #[test]
    fn missing_accessory_info() {
        assert!(
            err(&fixture("missing-accessory-info"))
                .ends_with("AccessoryInfo.E1911A7085AA.json: not found")
        );
    }

    #[test]
    fn bad_env() {
        let cases = [
            (None, Some("203.0.113.10"), "RECORD_HOSTNAME is not set"),
            (Some(""), Some("203.0.113.10"), "RECORD_HOSTNAME is not set"),
            (Some("h"), None, "RECORD_ADDRESSES is not set"),
            (Some("h"), Some(" , "), "RECORD_ADDRESSES is not set"),
            (
                Some("h"),
                Some("203.0.113.10,not-an-ip"),
                "not an IPv4 address: \"not-an-ip\"",
            ),
        ];
        for (hostname, addresses, msg) in cases {
            let env = Env {
                hostname: hostname.map(Into::into),
                addresses: addresses.map(Into::into),
            };
            let e = build(&fixture("unpaired"), &env).unwrap_err();
            assert!(e.contains(msg), "{e}");
        }
    }

    #[test]
    fn bad_hostname_fails_contract_validation() {
        let env = Env {
            hostname: Some("bad.host".into()),
            ..env()
        };
        let record = build(&fixture("unpaired"), &env).unwrap();
        assert!(record.validate().iter().any(|e| e.contains("hostname")));
    }

    #[test]
    fn disable_identifying_material() {
        let t = TempDir::with_fixture("unpaired");
        edit_json(&t.path().join("config.json"), |c| {
            c["bridge"]["hap"] = serde_json::json!({"disableIdentifyingMaterial": true});
        });
        assert_eq!(build(t.path(), &env()).unwrap().instance_name, "Homebridge");
    }

    #[test]
    fn config_version_bounds_and_defaults() {
        let t = TempDir::with_fixture("unpaired");
        for (value, want) in [
            (Value::Null, "1"),
            (0.into(), "1"),
            (65535.into(), "65535"),
            (65536.into(), "1"),
            (65538.into(), "2"),
        ] {
            edit_json(&t.path().join(INFO), |i| i["configVersion"] = value.clone());
            assert_eq!(build(t.path(), &env()).unwrap().txt["c#"], want, "{value}");
        }
    }

    #[test]
    fn missing_category_is_other() {
        let t = TempDir::with_fixture("unpaired");
        edit_json(&t.path().join(INFO), |i| {
            i.as_object_mut().unwrap().remove("category");
        });
        assert_eq!(build(t.path(), &env()).unwrap().txt["ci"], "1");
    }

    #[test]
    fn config_errors() {
        for (key, value, msg) in [
            ("port", Value::Null, "bridge.port"),
            ("port", 0.into(), "bridge.port"),
            ("port", 70000.into(), "bridge.port"),
            ("username", "E1:91:1A:70:85".into(), "bridge.username"),
            ("username", Value::Null, "bridge.username"),
            ("name", 5.into(), "bridge.name"),
        ] {
            let t = TempDir::with_fixture("unpaired");
            edit_json(&t.path().join("config.json"), |c| {
                c["bridge"][key] = value.clone()
            });
            let e = err(t.path());
            assert!(e.contains(msg), "{key}={value}: {e}");
        }
    }

    #[test]
    fn accessory_info_errors() {
        for (key, value, msg) in [
            ("signSk", "00".repeat(10).into(), "signSk/signPk"),
            ("signPk", Value::Null, "signSk/signPk"),
            ("setupID", "".into(), "no setupID"),
            ("pairedClients", serde_json::json!(["x"]), "pairedClients"),
            ("configVersion", "4".into(), "configVersion"),
            ("category", (-2).into(), "category"),
        ] {
            let t = TempDir::with_fixture("unpaired");
            edit_json(&t.path().join(INFO), |i| i[key] = value.clone());
            let e = err(t.path());
            assert!(e.contains(msg), "{key}={value}: {e}");
        }
    }

    #[test]
    fn bad_json() {
        let t = TempDir::with_fixture("unpaired");
        fs::write(t.path().join("config.json"), "{not json").unwrap();
        assert!(err(t.path()).contains("config.json"));
    }

    #[test]
    fn byte_order_mark_is_ignored() {
        let t = TempDir::with_fixture("unpaired");
        let path = t.path().join("config.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("\u{feff}{text}")).unwrap();
        assert_eq!(build(t.path(), &env()).unwrap(), expected("unpaired"));
    }
}
