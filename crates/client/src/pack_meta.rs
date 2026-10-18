//! The `.mcmeta` sections the resource system reads, as the 1.6.4 metadata serializers read them
//! (`AbstractResourceMetadataSerializer`, `PackMetadataSerializer`, `LanguageMetadataSerializer`,
//! `TextureMetadataSerializer`, `ResourceMetadataSerializers.readMetadata`), on Gson's primitive rules: a JSON number
//! reads as an `int` by truncation, a string by `Integer.parseInt`, a boolean never as a number.
//!
//! Not ported: Gson's lenient syntax (`JsonParser` parses leniently: comments, unquoted or single-quoted names and
//! strings, `;` separators). The files are parsed as strict JSON; a pack whose `pack.mcmeta` only Gson reads is dropped
//! from the list like a broken one.

use serde_json::{Map, Value};

/// `new JsonParser().parse(reader).getAsJsonObject()`: the root must be an object.
pub fn parse_object(bytes: &[u8]) -> Result<Map<String, Value>, String> {
    // (`InputStreamReader` with the default charset: UTF-8 here; invalid bytes become U+FFFD)
    let text = String::from_utf8_lossy(bytes);
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(other) => Err(format!("Not a JSON Object: {other}")),
        Err(e) => Err(e.to_string()),
    }
}

/// `JsonPrimitive.getAsString()` (None: not a primitive).
pub fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `JsonPrimitive.getAsInt()` of a primitive: `Err` is a `NumberFormatException`.
pub fn as_int(v: &Value) -> Result<i32, ()> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i32)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i32)
            } else {
                // (`BigDecimal(text).intValue()`: the integer part, low 32 bits)
                Ok(n.as_f64().map_or(0, |f| f as i64 as i32))
            }
        }
        Value::String(s) => s.parse::<i32>().map_err(|_| ()),
        // (`Integer.parseInt("true")`)
        Value::Bool(_) => Err(()),
        _ => Err(()),
    }
}

/// `getIntOrDefault(json, key, default, min, max)`; `section` is the serializer's name (`animation`, `pack`).
pub fn int_or_default(section: &str, v: Option<&Value>, key: &str, default: Option<i32>, min: i32, max: i32) -> Result<i32, String> {
    let name = format!("{section}->{key}");
    let Some(v) = v else {
        return default.ok_or_else(|| format!("Missing {name}: expected int"));
    };
    if !matches!(v, Value::Number(_) | Value::String(_) | Value::Bool(_)) {
        return Err(format!("Invalid {name}: expected int, was {v}"));
    }
    let i = as_int(v).map_err(|_| format!("Invalid {name}: expected int, was {v}"))?;
    if i < min {
        Err(format!("Invalid {name}: expected int >= {min}, was {i}"))
    } else if i > max {
        Err(format!("Invalid {name}: expected int <= {max}, was {i}"))
    } else {
        Ok(i)
    }
}

/// `getStringOrDefault(json, key, default, minLength, maxLength)` (lengths in UTF-16 units).
pub fn string_or_default(section: &str, v: Option<&Value>, key: &str, default: Option<&str>, min: usize, max: usize) -> Result<String, String> {
    let name = format!("{section}->{key}");
    let Some(v) = v else {
        return default.map(str::to_string).ok_or_else(|| format!("Missing {name}: expected string"));
    };
    let Some(s) = as_string(v) else {
        return Err(format!("Invalid {name}: expected string, was {v}"));
    };
    let len = s.encode_utf16().count();
    if len < min {
        Err(format!("Invalid {name}: expected string length >= {min}, was {s}"))
    } else if len > max {
        Err(format!("Invalid {name}: expected string length <= {max}, was {s}"))
    } else {
        Ok(s)
    }
}

/// `getBooleanOrDefault(json, key, default)`: a primitive reads by `Boolean.parseBoolean(getAsString())`.
pub fn bool_or_default(section: &str, v: Option<&Value>, key: &str, default: Option<bool>) -> Result<bool, String> {
    let name = format!("{section}->{key}");
    let Some(v) = v else {
        return default.ok_or_else(|| format!("Missing {name}: expected boolean"));
    };
    match v {
        Value::Bool(b) => Ok(*b),
        Value::String(s) => Ok(s.eq_ignore_ascii_case("true")),
        Value::Number(n) => Ok(n.to_string().eq_ignore_ascii_case("true")),
        _ => Err(format!("Invalid {name}: expected boolean, was {v}")),
    }
}

/// `ResourceMetadataSerializers.readMetadata(name, json)`: `Ok(None)` when the section is absent, an error when it is
/// not an object.
pub fn section<'a>(root: &'a Map<String, Value>, name: &str) -> Result<Option<&'a Map<String, Value>>, String> {
    match root.get(name) {
        None => Ok(None),
        Some(Value::Object(m)) => Ok(Some(m)),
        Some(other) => Err(format!("Invalid metadata for '{name}' - expected object, found {other}")),
    }
}

/// `ResourcePackMetadata`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackMetadata {
    pub description: String,
    pub format: i32,
}

/// `CustomResourcePack.getMetadataSection(serializers, stream, "pack")` on the file's bytes: `Ok(None)` when it has no
/// `pack` section; any `Err` is an exception in vanilla (the pack is left out of the list).
pub fn read_pack(bytes: &[u8]) -> Result<Option<PackMetadata>, String> {
    let root = parse_object(bytes)?;
    let Some(p) = section(&root, "pack")? else { return Ok(None) };
    let description = string_or_default("pack", p.get("description"), "description", None, 1, i32::MAX as usize)?;
    let format = int_or_default("pack", p.get("pack_format"), "pack_format", None, 1, i32::MAX)?;
    Ok(Some(PackMetadata { description, format }))
}

/// A `Language` (`code`, and the labels as `Language.toString` shows them: `<name> (<region>)` of the JSON).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageDef {
    pub code: String,
    pub name: String,
    pub region: String,
    pub bidirectional: bool,
}

/// `LanguageMetadataSerializer` on the `language` section of a `pack.mcmeta`: `Ok(vec![])` when it has none.
pub fn read_languages(bytes: &[u8]) -> Result<Vec<LanguageDef>, String> {
    let root = parse_object(bytes)?;
    let Some(langs) = section(&root, "language")? else { return Ok(Vec::new()) };
    let mut out: Vec<LanguageDef> = Vec::new();
    for (code, v) in langs {
        let Value::Object(o) = v else {
            return Err(format!("Invalid language->'{code}': expected object, was {v}"));
        };
        let region = string_or_default("language", o.get("region"), "region", Some(""), 0, i32::MAX as usize)?;
        let name = string_or_default("language", o.get("name"), "name", Some(""), 0, i32::MAX as usize)?;
        let bidirectional = bool_or_default("language", o.get("bidirectional"), "bidirectional", Some(false))?;
        if region.is_empty() {
            return Err(format!("Invalid language->'{code}'->region: empty value"));
        }
        if name.is_empty() {
            return Err(format!("Invalid language->'{code}'->name: empty value"));
        }
        if out.iter().any(|l| l.code == *code) {
            return Err(format!("Duplicate language->'{code}' defined"));
        }
        out.push(LanguageDef { code: code.clone(), name, region, bidirectional });
    }
    Ok(out)
}

/// `TextureMetadata` (`blur`, `clamp`) from the `texture` section of a texture's `.mcmeta`: `Ok(None)` without one.
pub fn read_texture(bytes: &[u8]) -> Result<Option<(bool, bool)>, String> {
    let root = parse_object(bytes)?;
    let Some(t) = section(&root, "texture")? else { return Ok(None) };
    let blur = bool_or_default("texture", t.get("blur"), "blur", Some(false))?;
    let clamp = bool_or_default("texture", t.get("clamp"), "clamp", Some(false))?;
    Ok(Some((blur, clamp)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_section_needs_a_description_and_a_format() {
        let ok = read_pack(br#"{"pack":{"pack_format":1,"description":"Hello"}}"#).unwrap().unwrap();
        assert_eq!(ok, PackMetadata { description: "Hello".into(), format: 1 });
        // no section at all: a pack is listed with the red "Invalid pack.mcmeta" text
        assert_eq!(read_pack(br#"{"language":{}}"#).unwrap(), None);
        // everything else is an exception: description missing / empty / an object, format missing / 0 / "x"
        for bad in [
            &br#"{"pack":{"pack_format":1}}"#[..],
            br#"{"pack":{"pack_format":1,"description":""}}"#,
            br#"{"pack":{"pack_format":1,"description":{"a":1}}}"#,
            br#"{"pack":{"description":"x"}}"#,
            br#"{"pack":{"pack_format":0,"description":"x"}}"#,
            br#"{"pack":{"pack_format":"x","description":"x"}}"#,
            br#"{"pack":{"pack_format":true,"description":"x"}}"#,
            br#"{"pack":"x"}"#,
            br#"{"pack":{"pack_format":null,"description":"x"}}"#,
            b"[]",
            b"not json",
            b"",
        ] {
            assert!(read_pack(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn gson_reads_numbers_strings_and_booleans_as_it_does() {
        // 1.9 -> 1, "7" -> 7, a number as description -> its text
        let m = read_pack(br#"{"pack":{"pack_format":1.9,"description":42}}"#).unwrap().unwrap();
        assert_eq!((m.format, m.description.as_str()), (1, "42"));
        let m = read_pack(br#"{"pack":{"pack_format":"7","description":true}}"#).unwrap().unwrap();
        assert_eq!((m.format, m.description.as_str()), (7, "true"));
        // 2^32 + 3 wraps like (int) of the long
        assert_eq!(int_or_default("x", Some(&serde_json::json!(4294967299u64)), "k", None, i32::MIN, i32::MAX).unwrap(), 3);
        // the bounds are checked after the conversion
        assert!(int_or_default("x", Some(&serde_json::json!(-1)), "k", None, 0, 5).unwrap_err().contains(">= 0"));
        assert!(int_or_default("x", Some(&serde_json::json!(6)), "k", None, 0, 5).unwrap_err().contains("<= 5"));
        assert_eq!(int_or_default("x", None, "k", Some(9), 0, 5).unwrap(), 9);
        // booleans: parseBoolean of the text
        assert!(bool_or_default("x", Some(&serde_json::json!("TRUE")), "k", None).unwrap());
        assert!(!bool_or_default("x", Some(&serde_json::json!(1)), "k", None).unwrap());
        assert!(bool_or_default("x", Some(&serde_json::json!([1])), "k", None).is_err());
    }

    #[test]
    fn languages_need_a_region_and_a_name() {
        let l = read_languages(br#"{"language":{"de_DE":{"name":"Deutsch","region":"Deutschland"},"he_IL":{"name":"x","region":"y","bidirectional":true}}}"#).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].code, "de_DE");
        assert!(l[1].bidirectional);
        assert_eq!(read_languages(br#"{"pack":{}}"#).unwrap(), vec![]);
        assert!(read_languages(br#"{"language":{"x":{"name":"n"}}}"#).is_err());
        assert!(read_languages(br#"{"language":{"x":{"region":"r"}}}"#).is_err());
        assert!(read_languages(br#"{"language":{"x":"y"}}"#).is_err());
    }

    #[test]
    fn texture_flags_default_to_off() {
        assert_eq!(read_texture(br#"{"texture":{"blur":true}}"#).unwrap(), Some((true, false)));
        assert_eq!(read_texture(br#"{"animation":{}}"#).unwrap(), None);
        assert!(read_texture(br#"{"texture":{"blur":{}}}"#).is_err());
    }
}
