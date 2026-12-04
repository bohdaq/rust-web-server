//! PATCH operations (RFC 7644 §3.5.2) on a resource's attributes, with the
//! variants IdPs send: capitalized ops (`Replace`), a remove with a list
//! of member values instead of a filter, a pathless replace with dotted
//! keys (`name.givenName`), and an `add`/`replace` through an `eq` filter
//! that matches nothing (it creates that element).

use super::filter::{self, Filter, Op, PatchPath};
use crate::service_discovery::json_lite::JsonValue;

/// An error: SCIM `scimType` and detail.
pub type PatchError = (&'static str, String);

const READ_ONLY: [&str; 4] = ["id", "meta", "schemas", "groups"];

/// Apply one operation to `attrs` (a JSON object).
pub fn apply(attrs: &mut JsonValue, op: &JsonValue) -> Result<(), PatchError> {
    let name = filter::get(op, "op").and_then(JsonValue::as_str).unwrap_or("").to_ascii_lowercase();
    let value = filter::get(op, "value").cloned();
    let path = match filter::get(op, "path") {
        None | Some(JsonValue::Null) => None,
        Some(JsonValue::String(p)) if p.trim().is_empty() => None,
        Some(JsonValue::String(p)) => Some(filter::parse_path(&strip_urn(p)).map_err(|e| ("invalidPath", e))?),
        Some(_) => return Err(("invalidPath", "path must be a string".to_string())),
    };
    if let Some(p) = &path {
        if READ_ONLY.iter().any(|r| r.eq_ignore_ascii_case(&p.attr)) {
            return Err(("mutability", format!("{} can't be changed", p.attr)));
        }
    }
    match (name.as_str(), path) {
        ("add" | "replace", None) => {
            let Some(JsonValue::Object(pairs)) = value else {
                return Err(("invalidValue", format!("{name} without a path needs an object value")));
            };
            for (key, v) in pairs {
                let key = strip_urn(&key);
                if READ_ONLY.iter().any(|r| r.eq_ignore_ascii_case(&key)) || key.to_ascii_lowercase().starts_with("urn:") {
                    continue;
                }
                let p = filter::parse_path(&key).map_err(|e| ("invalidPath", e))?;
                set(attrs, &p, v, name == "add")?;
            }
            Ok(())
        }
        ("add" | "replace", Some(p)) => {
            let v = value.ok_or(("invalidValue", format!("{name} needs a value")))?;
            set(attrs, &p, v, name == "add")
        }
        ("remove", None) => Err(("noTarget", "remove needs a path".to_string())),
        ("remove", Some(p)) => {
            remove(attrs, &p, value.as_ref());
            Ok(())
        }
        _ => Err(("invalidSyntax", format!("unknown op {name:?} (add, replace or remove)"))),
    }
}

/// A path or key without the core schema URN.
fn strip_urn(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    for prefix in ["urn:ietf:params:scim:schemas:core:2.0:user:", "urn:ietf:params:scim:schemas:core:2.0:group:"] {
        if lower.starts_with(prefix) {
            return text[prefix.len()..].to_string();
        }
    }
    text.to_string()
}

fn pairs(value: &mut JsonValue) -> &mut Vec<(String, JsonValue)> {
    if !matches!(value, JsonValue::Object(_)) {
        *value = JsonValue::Object(Vec::new());
    }
    match value {
        JsonValue::Object(p) => p,
        _ => unreachable!(),
    }
}

fn slot<'a>(obj: &'a mut JsonValue, name: &str) -> Option<&'a mut JsonValue> {
    pairs(obj).iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

/// Set attribute `name` of `obj` (keeping the existing key's spelling).
fn put(obj: &mut JsonValue, name: &str, value: JsonValue) {
    match slot(obj, name) {
        Some(existing) => *existing = value,
        None => pairs(obj).push((name.to_string(), value)),
    }
}

fn drop_attr(obj: &mut JsonValue, name: &str) {
    pairs(obj).retain(|(k, _)| !k.eq_ignore_ascii_case(name));
}

/// Whether two multi-valued elements are the same value (by `value`, else equal).
fn same(a: &JsonValue, b: &JsonValue) -> bool {
    match (filter::get(a, "value"), filter::get(b, "value")) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// `add` (merge, append) or `replace` (overwrite) at `path`.
fn set(attrs: &mut JsonValue, path: &PatchPath, value: JsonValue, add: bool) -> Result<(), PatchError> {
    match (&path.filter, &path.sub) {
        (None, None) => {
            match (slot(attrs, &path.attr), value) {
                // Add to a multi-valued attribute: append what isn't there yet.
                (Some(JsonValue::Array(items)), JsonValue::Array(new)) if add => {
                    for item in new {
                        if let Some(old) = items.iter_mut().find(|i| same(i, &item)) {
                            *old = item;
                        } else {
                            items.push(item);
                        }
                    }
                }
                (Some(JsonValue::Array(items)), one @ JsonValue::Object(_)) if add => {
                    if !items.iter().any(|i| same(i, &one)) {
                        items.push(one);
                    }
                }
                // Add to a complex attribute: merge its sub-attributes.
                (Some(existing @ JsonValue::Object(_)), JsonValue::Object(new)) if add => {
                    for (k, v) in new {
                        put(existing, &k, v);
                    }
                }
                (_, value) => put(attrs, &path.attr, value),
            }
            Ok(())
        }
        (None, Some(sub)) => {
            let parent = match slot(attrs, &path.attr) {
                Some(p) => p,
                None => {
                    pairs(attrs).push((path.attr.clone(), JsonValue::Object(Vec::new())));
                    slot(attrs, &path.attr).expect("just added")
                }
            };
            match parent {
                // `emails.value` on a list: every element.
                JsonValue::Array(items) => items.iter_mut().for_each(|i| put(i, sub, value.clone())),
                parent => put(parent, sub, value),
            }
            Ok(())
        }
        (Some(f), sub) => {
            let items = match slot(attrs, &path.attr) {
                Some(JsonValue::Array(items)) => items,
                _ => {
                    put(attrs, &path.attr, JsonValue::Array(Vec::new()));
                    match slot(attrs, &path.attr) {
                        Some(JsonValue::Array(items)) => items,
                        _ => unreachable!(),
                    }
                }
            };
            let mut hit = false;
            for item in items.iter_mut().filter(|i| filter::matches(f, i)) {
                hit = true;
                match (sub, &value) {
                    (Some(sub), v) => put(item, sub, v.clone()),
                    (None, JsonValue::Object(new)) => new.iter().for_each(|(k, v)| put(item, k, v.clone())),
                    (None, v) => *item = v.clone(),
                }
            }
            if !hit {
                // `emails[type eq "work"].value`: make that element.
                let Some(mut element) = element_for(f) else {
                    return Err(("noTarget", format!("nothing in {} matches the filter", path.attr)));
                };
                match (sub, value) {
                    (Some(sub), v) => put(&mut element, sub, v),
                    (None, JsonValue::Object(new)) => new.into_iter().for_each(|(k, v)| put(&mut element, &k, v)),
                    (None, _) => return Err(("invalidValue", "a value for a filtered path must be an object".to_string())),
                }
                items.push(element);
            }
            Ok(())
        }
    }
}

/// The element an `a eq "x" and b eq "y"` filter describes, if it's only that.
fn element_for(f: &Filter) -> Option<JsonValue> {
    let mut out = JsonValue::Object(Vec::new());
    let mut stack = vec![f];
    while let Some(f) = stack.pop() {
        match f {
            Filter::And(a, b) => {
                stack.push(a);
                stack.push(b);
            }
            Filter::Compare(path, Op::Eq, v) if path.sub.is_none() => put(&mut out, &path.attr, v.clone()),
            _ => return None,
        }
    }
    Some(out)
}

/// `remove` at `path`; `value` (a list of `{"value": …}`) narrows a
/// multi-valued remove to those elements.
fn remove(attrs: &mut JsonValue, path: &PatchPath, value: Option<&JsonValue>) {
    match (&path.filter, &path.sub) {
        (None, None) => match (slot(attrs, &path.attr), value) {
            (Some(JsonValue::Array(items)), Some(JsonValue::Array(gone))) => items.retain(|i| !gone.iter().any(|g| same(i, g))),
            (Some(JsonValue::Array(items)), Some(one @ JsonValue::Object(_))) => items.retain(|i| !same(i, one)),
            _ => drop_attr(attrs, &path.attr),
        },
        (None, Some(sub)) => match slot(attrs, &path.attr) {
            Some(JsonValue::Array(items)) => items.iter_mut().for_each(|i| drop_attr(i, sub)),
            Some(parent @ JsonValue::Object(_)) => drop_attr(parent, sub),
            _ => {}
        },
        (Some(f), sub) => {
            if let Some(JsonValue::Array(items)) = slot(attrs, &path.attr) {
                match sub {
                    None => items.retain(|i| !filter::matches(f, i)),
                    Some(sub) => items.iter_mut().filter(|i| filter::matches(f, i)).for_each(|i| drop_attr(i, sub)),
                }
            }
        }
    }
}

/// Take member `id` out of a group's `members`.
pub fn remove_member(attrs: &mut JsonValue, id: &str) {
    if let Some(JsonValue::Array(items)) = slot(attrs, "members") {
        items.retain(|m| filter::get(m, "value").and_then(JsonValue::as_str) != Some(id));
    }
}
