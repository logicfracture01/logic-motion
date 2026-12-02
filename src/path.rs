//! Dot/bracket property paths over `Json`, matching the JavaScript engine.

use crate::json::Json;
use crate::util::{LogicError, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Name(String),
    Index(usize),
}

/// Split `a.b[0].c` / `a["b"].c` into keys.
pub fn split_path(p: &str) -> Result<Vec<Key>> {
    let s = p.trim();
    if s.is_empty() {
        return Err(LogicError::invalid("empty property path"));
    }
    let bytes = s.as_bytes();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'.' => {
                i += 1;
            }
            b'[' => {
                let close = s[i..]
                    .find(']')
                    .ok_or_else(|| LogicError::invalid(format!("invalid property path: {p}")))?;
                let inner = s[i + 1..i + close].trim();
                if (inner.starts_with('"') && inner.ends_with('"'))
                    || (inner.starts_with('\'') && inner.ends_with('\''))
                {
                    keys.push(Key::Name(inner[1..inner.len() - 1].to_string()));
                } else {
                    let n: usize = inner
                        .parse()
                        .map_err(|_| LogicError::invalid(format!("invalid property path: {p}")))?;
                    keys.push(Key::Index(n));
                }
                i += close + 1;
            }
            _ => {
                let start = i;
                while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                    i += 1;
                }
                let name = s[start..i].trim();
                if name.is_empty() {
                    return Err(LogicError::invalid(format!("invalid property path: {p}")));
                }
                keys.push(Key::Name(name.to_string()));
            }
        }
    }
    if keys.is_empty() {
        return Err(LogicError::invalid("empty property path"));
    }
    Ok(keys)
}

/// Read a path, returning a clone of the value or `None`.
pub fn get_path<'a>(root: &'a Json, path: &str) -> Option<&'a Json> {
    let keys = split_path(path).ok()?;
    let mut cur = root;
    for key in keys {
        cur = match key {
            Key::Name(n) => cur.get(&n)?,
            Key::Index(i) => cur.as_arr()?.get(i)?,
        };
    }
    Some(cur)
}

pub fn has_path(root: &Json, path: &str) -> bool {
    get_path(root, path).is_some()
}

/// Set a path, creating intermediate objects/arrays as the JS engine does.
pub fn set_path(root: &mut Json, path: &str, value: Json) -> Result<()> {
    let keys = split_path(path)?;
    let mut cur = root;
    for (idx, key) in keys.iter().enumerate() {
        let last = idx == keys.len() - 1;
        if last {
            match key {
                Key::Name(n) => {
                    cur.set(n, value);
                    return Ok(());
                }
                Key::Index(i) => {
                    let arr = cur.as_arr_mut().ok_or_else(|| {
                        LogicError::invalid(format!("path segment [{i}] is not an array"))
                    })?;
                    while arr.len() <= *i {
                        arr.push(Json::Null);
                    }
                    arr[*i] = value;
                    return Ok(());
                }
            }
        }
        let next_is_index = matches!(keys[idx + 1], Key::Index(_));
        match key {
            Key::Name(n) => {
                let present = cur.get(n).is_some();
                if !present {
                    cur.set(n, if next_is_index { Json::Arr(vec![]) } else { Json::obj() });
                }
                cur = cur.get_mut(n).unwrap();
            }
            Key::Index(i) => {
                let arr = cur.as_arr_mut().ok_or_else(|| {
                    LogicError::invalid(format!("path segment [{i}] is not an array"))
                })?;
                while arr.len() <= *i {
                    arr.push(if next_is_index { Json::Arr(vec![]) } else { Json::obj() });
                }
                cur = &mut arr[*i];
            }
        }
    }
    Ok(())
}

pub fn delete_path(root: &mut Json, path: &str) -> bool {
    let mut keys = match split_path(path) {
        Ok(k) => k,
        Err(_) => return false,
    };
    let last = match keys.pop() {
        Some(k) => k,
        None => return false,
    };
    let mut cur = root;
    for key in keys {
        cur = match key {
            Key::Name(n) => match cur.get_mut(&n) {
                Some(v) => v,
                None => return false,
            },
            Key::Index(i) => match cur.as_arr_mut().and_then(|a| a.get_mut(i)) {
                Some(v) => v,
                None => return false,
            },
        };
    }
    match last {
        Key::Name(n) => cur.remove(&n).is_some(),
        Key::Index(i) => match cur.as_arr_mut() {
            Some(arr) if i < arr.len() => {
                arr.remove(i);
                true
            }
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_roundtrip() {
        let mut v = Json::obj();
        set_path(&mut v, "transform.position[1]", Json::num(20.0)).unwrap();
        assert_eq!(get_path(&v, "transform.position[1]").unwrap().as_f64(), Some(20.0));
        assert!(has_path(&v, "transform.position"));
        assert!(delete_path(&mut v, "transform.position[1]"));
        assert!(!has_path(&v, "transform.position[1]"));
    }

    #[test]
    fn quoted_keys() {
        let keys = split_path("animators[0].range[\"start\"]").unwrap();
        assert_eq!(keys.len(), 4);
        assert_eq!(keys[3], Key::Name("start".into()));
    }
}
