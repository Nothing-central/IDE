//! Port of `nopt@10.0.1` — `lib/nopt.js` + `lib/nopt-lib.js` + `lib/type-defs.js`
//! as used by `@npmcli/config`.
//!
//! `nopt.js` is a singleton wrapper around `nopt-lib.js` plus a mutable
//! `nopt.typeDefs` global and global `invalidHandler`/`unknownHandler`/
//! `abbrevHandler` hooks. Rust has no such singleton, so:
//!
//! * `parse()`/`clean()` take the type map and return every handler event
//!   instead of calling through globals (`invalid`, `unknown`, `abbrevs` on
//!   [`NoptResult`]). `Config` replays them in the same order it used to
//!   receive them.
//! * `typeDefs` is [`crate::type_defs`]; type identity is
//!   [`ConfigType`] (see that module).
//! * `abbrev` is `libnthabbrev::abbrev`.
//!
//! FLAG: `resolveShort` in JS lazily rewrites a shorthand's string value into
//! an array (`shorthands[arg] = shorthands[arg].split(/\s+/)`). The Rust
//! shorthand map already stores `Vec<String>`, so that mutation is not needed
//! and the map is not mutated.

use crate::type_defs::{self, ConfigType};
use crate::value::{parse_date, Map, Value};
use libnthabbrev::abbrev;

/// One `invalidHandler(k, val, type, source)` call collected by [`parse`]/
/// [`clean`].
#[derive(Clone, Debug, PartialEq)]
pub struct Invalid {
    pub key: String,
    pub value: Value,
    pub types: Vec<ConfigType>,
}

/// The result of `nopt(types, shorthands, args)`.
#[derive(Clone, Debug, Default)]
pub struct NoptResult {
    pub data: Map,
    /// `argv.remain`
    pub remain: Vec<String>,
    /// `argv.original`
    pub original: Vec<String>,
    pub invalid: Vec<Invalid>,
    /// `unknownHandler(k, next)` calls.
    pub unknown: Vec<(String, Option<String>)>,
    /// `abbrevHandler(short, long)` calls.
    pub abbrevs: Vec<(String, String)>,
}

/// `nopt(types, shorthands, args, slice = 2)` with the slice already applied.
pub fn parse(
    args: &[String],
    types: &Map<Vec<ConfigType>>,
    shorthands: &Map<Vec<String>>,
) -> NoptResult {
    let mut args: Vec<String> = args.to_vec();
    let original = args.clone();
    let mut data = Map::new();
    let mut remain = Vec::new();
    let mut unknown = Vec::new();
    let mut abbrevs = Vec::new();

    parse_args(
        &mut args,
        &mut data,
        &mut remain,
        types,
        shorthands,
        &mut unknown,
        &mut abbrevs,
    );

    let invalid = clean_events(&mut data, types, &mut unknown);

    NoptResult {
        data,
        remain,
        original,
        invalid,
        unknown,
        abbrevs,
    }
}

/// `resolveShort(arg, shortAbbr, abbrevs, { shorthands, abbrevHandler })`
fn resolve_short(
    arg: &str,
    shorthands: &Map<Vec<String>>,
    abbrevs: &std::collections::BTreeMap<String, String>,
    short_abbr: &std::collections::BTreeMap<String, String>,
    events: &mut Vec<(String, String)>,
) -> Option<Vec<String>> {
    let stripped = arg.trim_start_matches('-');

    // if it's an exact known option, then don't go any further
    if abbrevs.get(stripped).map(String::as_str) == Some(stripped) {
        return None;
    }

    // if it's an exact known shortopt, same deal
    if let Some(expansion) = shorthands.get(stripped) {
        return Some(expansion.clone());
    }

    // a set of single-char shorthands glommed together, like `npm ls -glp`
    let singles: Vec<char> = stripped.chars().collect();
    if !singles.is_empty()
        && singles
            .iter()
            .all(|c| shorthands.contains_key(c.to_string().as_str()))
    {
        if singles.iter().map(|c| c.to_string()).collect::<String>() == stripped {
            let mut expansion = Vec::new();
            for c in singles {
                expansion.extend(shorthands.get(&c.to_string()).cloned().unwrap_or_default());
            }
            return Some(expansion);
        }
    }

    // if it's an arg abbrev, and not a literal shorthand, prefer the arg
    if abbrevs.contains_key(stripped) && !shorthands.contains_key(stripped) {
        return None;
    }

    // if it's an abbr for a shorthand, then use that
    let stripped = if let Some(resolved) = short_abbr.get(stripped) {
        events.push((stripped.to_string(), resolved.clone()));
        resolved.clone()
    } else {
        stripped.to_string()
    };

    shorthands.get(&stripped).cloned()
}

/// `parse(args, data, remain, {...})`
#[allow(clippy::too_many_arguments)]
fn parse_args(
    args: &mut Vec<String>,
    data: &mut Map,
    remain: &mut Vec<String>,
    types: &Map<Vec<ConfigType>>,
    shorthands: &Map<Vec<String>>,
    unknown: &mut Vec<(String, Option<String>)>,
    abbrev_events: &mut Vec<(String, String)>,
) {
    // Abbreviation maps cover every option name and shorthand. Build them
    // lazily: an argument that is an exact option name (and not a prefix of a
    // longer option name) or an exact shorthand resolves without them. This
    // keeps short commands like `--version` and ordinary flag parsing cheap.
    let mut abbrevs_cache: Option<std::collections::BTreeMap<String, String>> = None;
    let mut short_abbr_cache: Option<std::collections::BTreeMap<String, String>> = None;

    let mut i = 0usize;
    while i < args.len() {
        let mut arg = args[i].clone();

        if is_double_dash_only(&arg) {
            // done with keys; the rest are args
            remain.extend(args[i + 1..].iter().cloned());
            args[i] = "--".to_string();
            break;
        }

        let mut had_eq = false;
        let mut eq_value: Option<String> = None;
        if arg.starts_with('-') && arg.len() > 1 {
            if let Some(at) = arg.find('=') {
                had_eq = true;
                eq_value = Some(arg[at + 1..].to_string());
                arg = arg[..at].to_string();
                args[i] = arg.clone();
            }

            // see if it's a shorthand; if so, splice and back up to re-parse
            let stripped_arg = arg.trim_start_matches('-');
            let expansion = if exact_option_name(types, stripped_arg) {
                None
            } else if let Some(exact) = shorthands.get(stripped_arg) {
                Some(exact.clone())
            } else {
                if abbrevs_cache.is_none() {
                    let names: Vec<String> = types.keys().cloned().collect();
                    abbrevs_cache = Some(abbrev(&names));
                }
                if short_abbr_cache.is_none() {
                    let short_names: Vec<String> = shorthands.keys().cloned().collect();
                    short_abbr_cache = Some(abbrev(&short_names));
                }
                let abbrevs = abbrevs_cache.as_ref().expect("abbrevs built");
                let short_abbr = short_abbr_cache.as_ref().expect("short abbrevs built");
                resolve_short(&arg, shorthands, abbrevs, short_abbr, abbrev_events)
            };
            if let Some(expansion) = expansion {
                args.splice(i..i + 1, expansion.clone());
                if expansion.first() != Some(&arg) {
                    if i == 0 {
                        // `i--` below zero in JS would re-read index -1 (an
                        // undefined arg) and then continue at 0; there is
                        // nothing to re-read here, so restart at 0.
                        i = 0;
                    } else {
                        i -= 1;
                    }
                    continue;
                }
                // The splice may have replaced `arg` with something else; the
                // current slot is what JS re-parses next iteration.
            }

            let mut arg = args.get(i).cloned().unwrap_or_default();
            arg = arg.trim_start_matches('-').to_string();

            let mut no: Option<bool> = None;
            while arg.to_lowercase().starts_with("no-") {
                no = Some(!no.unwrap_or(false));
                arg = arg[3..].to_string();
            }

            // abbrev includes the original full string in its abbrev list; an
            // exact option name that is not a prefix of another option maps to
            // itself, so the map is only needed for other names.
            if !exact_option_name(types, &arg) {
                if abbrevs_cache.is_none() {
                    let names: Vec<String> = types.keys().cloned().collect();
                    abbrevs_cache = Some(abbrev(&names));
                }
                if let Some(resolved) = abbrevs_cache.as_ref().and_then(|map| map.get(&arg)) {
                    if resolved != &arg {
                        abbrev_events.push((arg.clone(), resolved.clone()));
                        arg = resolved.clone();
                    }
                }
            }

            let arg_type: Vec<ConfigType> = types.get(&arg).cloned().unwrap_or_default();
            let has_type = types.contains_key(&arg) && !arg_type.is_empty();
            let arg_type = arg_type;
            let is_type_array = if arg_type.len() == 1 {
                false
            } else {
                !arg_type.is_empty()
            };
            if arg_type.len() == 1 {
                // `argType = argType[0]` — keep the one element; `is_type_array`
                // carries the difference.
            }

            let is_array = (arg_type.len() == 1 && arg_type[0] == ConfigType::Array)
                || (is_type_array && arg_type.contains(&ConfigType::Array));

            // allow unknown things to be arrays if specified multiple times
            let mut is_array = is_array;
            if !has_type && data.contains_key(&arg) {
                if !matches!(data.get(&arg), Some(Value::List(_))) {
                    let previous = data.get(&arg).cloned().unwrap_or(Value::Undefined);
                    data.insert(arg.clone(), Value::List(vec![previous]));
                }
                is_array = true;
            }

            // `--key=value` takes its value from the split, so the next
            // argument is not consumed (JS nopt pushes the value back and
            // skips it explicitly).
            let mut la: Option<String> = if had_eq {
                eq_value.clone()
            } else {
                args.get(i + 1).cloned()
            };

            let null_literal_allowed = if arg_type.len() == 1 {
                arg_type[0] == ConfigType::Null
            } else {
                is_type_array && arg_type.contains(&ConfigType::Null)
            };
            let is_bool = no.is_some()
                || (arg_type.len() == 1 && arg_type[0] == ConfigType::Boolean)
                || (is_type_array && arg_type.contains(&ConfigType::Boolean))
                || (!has_type && !had_eq)
                || (la.as_deref() == Some("false") && null_literal_allowed);

            if !has_type {
                let hanging = !had_eq
                    && la
                        .as_deref()
                        .map(|value| {
                            !value.starts_with('-') && value != "true" && value != "false"
                        })
                        .unwrap_or(false);
                unknown.push((arg.clone(), if hanging { la.clone() } else { None }));
            }

            if is_bool {
                let mut value = Value::Bool(!no.unwrap_or(false));
                // also support --bool true or --bool false
                if la.as_deref() == Some("true") || la.as_deref() == Some("false") {
                    value = Value::Bool(la.as_deref() == Some("true"));
                    la = None;
                    if no.unwrap_or(false) {
                        value = Value::Bool(!value.truthy());
                    }
                    if !had_eq {
                        i += 1;
                    }
                }

                // also support "foo":[Boolean, "bar"] and "--foo bar"
                if is_type_array {
                    if let Some(candidate) = la.clone() {
                        if arg_type.contains(&ConfigType::Literal(candidate.clone())) {
                            value = Value::String(candidate);
                            i += usize::from(!had_eq);
                        } else if candidate == "null" && arg_type.contains(&ConfigType::Null) {
                            value = Value::Null;
                            i += usize::from(!had_eq);
                        } else if !candidate.is_empty()
                            && !is_two_dashes_then_nondash(&candidate)
                            && js_is_number(&candidate)
                            && arg_type.contains(&ConfigType::Number)
                        {
                            value = Value::Number(candidate.parse().unwrap_or(0.0));
                            i += usize::from(!had_eq);
                        } else if !candidate.starts_with('-')
                            && !candidate.is_empty()
                            && arg_type.contains(&ConfigType::String)
                        {
                            value = Value::String(candidate);
                            i += usize::from(!had_eq);
                        }
                    }
                }

                push_value(data, &arg, value, is_array);
                i += 1;
                continue;
            }

            if arg_type.len() == 1 && arg_type[0] == ConfigType::String && !had_eq {
                match &la {
                    None => la = Some(String::new()),
                    Some(value) if is_one_or_two_dash_nondash(value) => {
                        la = Some(String::new());
                        if i > 0 {
                            i -= 1;
                        }
                    }
                    _ => {}
                }
            }

            if let Some(value) = &la {
                if !had_eq && is_double_dash_only(value) {
                    la = None;
                    if i > 0 {
                        i -= 1;
                    }
                }
            }

            let value = match la {
                Some(value) => Value::String(value),
                None => Value::Bool(true),
            };
            push_value(data, &arg, value, is_array);
            i += 1;
            continue;
        }

        remain.push(arg);
        i += 1;
    }
}

/// True when `name` is a known option name whose abbreviation entry maps to
/// itself (no other option name starts with it). Such an argument never needs
/// the full abbreviation map.
fn exact_option_name(types: &Map<Vec<ConfigType>>, name: &str) -> bool {
    if name.is_empty() || !types.contains_key(name) {
        return false;
    }
    !types
        .keys()
        .any(|key| key.len() > name.len() && key.starts_with(name))
}

fn push_value(data: &mut Map, key: &str, value: Value, is_array: bool) {
    if is_array {
        match data.get_mut(key) {
            Some(Value::List(items)) => items.push(value),
            None => {
                data.insert(key.to_string(), Value::List(vec![value]));
            }
            Some(slot) => {
                let previous = slot.clone();
                *slot = Value::List(vec![previous, value]);
            }
        }
    } else {
        data.insert(key.to_string(), value);
    }
}

fn is_double_dash_only(arg: &str) -> bool {
    arg.len() >= 2 && arg.chars().all(|c| c == '-')
}

fn is_two_dashes_then_nondash(arg: &str) -> bool {
    arg.len() >= 3 && arg.starts_with("--") && !arg[2..].starts_with('-')
}

fn is_one_or_two_dash_nondash(arg: &str) -> bool {
    arg.len() >= 2 && arg.starts_with('-') && !arg[1..].starts_with('-')
}

fn js_is_number(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed.parse::<f64>().is_ok()
}

/// `clean(data, { types, typeDefs, invalidHandler })` — returns the collected
/// `invalidHandler` calls.
fn clean_events(
    data: &mut Map,
    types: &Map<Vec<ConfigType>>,
    _unknown: &mut Vec<(String, Option<String>)>,
) -> Vec<Invalid> {
    // `typeDefault = [false, true, null, String, Array]`
    let type_default: Vec<ConfigType> = vec![
        ConfigType::LiteralBool(false),
        ConfigType::LiteralBool(true),
        ConfigType::Null,
        ConfigType::String,
        ConfigType::Array,
    ];

    let mut invalid = Vec::new();
    let keys: Vec<String> = data.keys().cloned().collect();

    for key in keys {
        let mut value = data.get(&key).cloned().unwrap_or(Value::Undefined);
        let is_array = matches!(value, Value::List(_));
        let mut has_type = types.contains_key(&key);
        let mut raw_type: Vec<ConfigType> =
            if let Some(configured) = types.get(&key) {
                configured.clone()
            } else {
                type_default.clone()
            };

        if !is_array {
            value = Value::List(vec![value]);
        }
        if !has_type {
            raw_type = type_default.clone();
        }
        if raw_type.len() == 1 && raw_type[0] == ConfigType::Array {
            let mut combined = type_default.clone();
            combined.push(ConfigType::Array);
            raw_type = combined;
        }

        let mut values: Vec<Value> = match value {
            Value::List(items) => items,
            other => vec![other],
        };
        let mut cleaned: Vec<Value> = Vec::new();
        for mut item in values.drain(..) {
            if let Value::String(text) = &item {
                let trimmed = text.trim().to_string();
                let has = |config_type: &ConfigType| raw_type.contains(config_type);
                item = if trimmed == "null" && has(&ConfigType::Null) {
                    Value::Null
                } else if trimmed == "true"
                    && (has(&ConfigType::LiteralBool(true)) || has(&ConfigType::Boolean))
                {
                    Value::Bool(true)
                } else if trimmed == "false"
                    && (has(&ConfigType::LiteralBool(false)) || has(&ConfigType::Boolean))
                {
                    Value::Bool(false)
                } else if has(&ConfigType::Number) && js_is_number(&trimmed) {
                    Value::Number(trimmed.parse().unwrap_or(0.0))
                } else if has(&ConfigType::Date) && parse_date(&trimmed).is_some() {
                    parse_date(&trimmed).map(Value::Date).unwrap_or(Value::Undefined)
                } else {
                    Value::String(trimmed)
                };
            }

            if !has_type {
                // `if (!hasTypeDefault) return v` — typeDefault is always set
                // here (Config never passes `typeDefault`), so validate against
                // it instead of bailing out early.
                raw_type = type_default.clone();
            }

            // allow `--no-blah` to set 'blah' to null if null is allowed
            if item == Value::Bool(false)
                && raw_type.contains(&ConfigType::Null)
                && !(raw_type.contains(&ConfigType::LiteralBool(false))
                    || raw_type.contains(&ConfigType::Boolean))
            {
                item = Value::Null;
            }

            let mut single = Map::new();
            single.insert(key.clone(), item.clone());
            if !type_defs::validate(&mut single, &key, &item, &raw_type) {
                invalid.push(Invalid {
                    key: key.clone(),
                    value: item,
                    types: raw_type.clone(),
                });
                continue;
            }
            if let Some(validated) = single.get(&key) {
                cleaned.push(validated.clone());
            }
            has_type = true;
        }

        if cleaned.is_empty() && !raw_type.contains(&ConfigType::Array) {
            data.shift_remove(&key);
        } else if is_array {
            data.insert(key, Value::List(cleaned));
        } else {
            data.insert(key, cleaned.into_iter().next().unwrap_or(Value::Undefined));
        }
    }

    invalid
}

/// `clean(data, types, typeDefs)` (the public nopt export), used by
/// `Config#validate`.
pub fn clean(data: &mut Map, types: &Map<Vec<ConfigType>>) -> Vec<Invalid> {
    let mut unknown = Vec::new();
    clean_events(data, types, &mut unknown)
}

/// `validate(data, k, val, type)` — exposed because `Config` uses nopt's
/// validation directly nowhere else, but tests exercise it.
pub fn validate(data: &mut Map, key: &str, value: &Value, types: &[ConfigType]) -> bool {
    type_defs::validate(data, key, value, types)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types() -> Map<Vec<ConfigType>> {
        let mut types = Map::new();
        types.insert("global".to_string(), vec![ConfigType::Boolean]);
        types.insert("loglevel".to_string(), vec![ConfigType::Literal("info".into()), ConfigType::Literal("warn".into())]);
        types.insert("workspace".to_string(), vec![ConfigType::String, ConfigType::Array]);
        types.insert("name".to_string(), vec![ConfigType::String]);
        types
    }

    fn shorthands() -> Map<Vec<String>> {
        let mut shorthands = Map::new();
        shorthands.insert("g".to_string(), vec!["--global".to_string()]);
        shorthands.insert("d".to_string(), vec!["--loglevel".to_string(), "info".to_string()]);
        shorthands
    }

    #[test]
    fn booleans_negation_and_shorthand() {
        let result = parse(&["-g".into()], &types(), &shorthands());
        assert_eq!(result.data.get("global"), Some(&Value::Bool(true)));
        let result = parse(&["--no-global".into()], &types(), &shorthands());
        assert_eq!(result.data.get("global"), Some(&Value::Bool(false)));
    }

    #[test]
    fn shorthand_expansion_with_value() {
        let result = parse(&["-d".into()], &types(), &shorthands());
        assert_eq!(result.data.get("loglevel"), Some(&Value::str("info")));
    }

    #[test]
    fn equals_form_consumes_only_its_value() {
        let result = parse(
            &["--name=app".into(), "run".into()],
            &types(),
            &shorthands(),
        );
        assert_eq!(result.data.get("name"), Some(&Value::str("app")));
        assert_eq!(result.remain, vec!["run".to_string()]);

        let result = parse(
            &["--global=false".into(), "x".into()],
            &types(),
            &shorthands(),
        );
        assert_eq!(result.data.get("global"), Some(&Value::Bool(false)));
        assert_eq!(result.remain, vec!["x".to_string()]);
    }

    #[test]
    fn arrays_accumulate() {
        let result = parse(
            &["--workspace".into(), "a".into(), "--workspace".into(), "b".into()],
            &types(),
            &shorthands(),
        );
        assert_eq!(
            result.data.get("workspace"),
            Some(&Value::List(vec![Value::str("a"), Value::str("b")]))
        );
    }

    #[test]
    fn double_dash_ends_options() {
        let result = parse(
            &["--global".into(), "--".into(), "--name".into()],
            &types(),
            &shorthands(),
        );
        assert_eq!(result.remain, vec!["--name".to_string()]);
    }

    #[test]
    fn unknown_hanging_value_is_reported() {
        let result = parse(&["--wat".into(), "value".into()], &types(), &shorthands());
        assert_eq!(
            result.unknown,
            vec![("wat".to_string(), Some("value".to_string()))]
        );
    }
}
