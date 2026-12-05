//! Identifier casing, pluralization, and sanitization utilities for code generation.

/// Converts a `PascalCase`, `camelCase`, or `kebab-case` identifier to `snake_case`.
pub fn to_snake_case(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    let chars: Vec<char> = input.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if ch == '-' || ch == ' ' || ch == '.' {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            continue;
        }
        if ch.is_uppercase() {
            let prev_is_lower_or_digit =
                idx > 0 && (chars[idx - 1].is_lowercase() || chars[idx - 1].is_ascii_digit());
            let next_is_lower = idx + 1 < chars.len() && chars[idx + 1].is_lowercase();
            let prev_is_upper = idx > 0 && chars[idx - 1].is_uppercase();
            if !out.is_empty()
                && !out.ends_with('_')
                && (prev_is_lower_or_digit || (prev_is_upper && next_is_lower))
            {
                out.push('_');
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Converts an identifier to `kebab-case`.
pub fn to_kebab_case(input: &str) -> String {
    to_snake_case(input).replace('_', "-")
}

/// Converts a `snake_case`, `kebab-case`, or mixed identifier to `PascalCase`.
pub fn to_pascal_case(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for segment in input.split(|c: char| !c.is_alphanumeric()) {
        if segment.is_empty() {
            continue;
        }
        if segment.eq_ignore_ascii_case("jsonld") {
            out.push_str("JsonLd");
            continue;
        }
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            for upper in first.to_uppercase() {
                out.push(upper);
            }
            out.extend(chars);
        }
    }
    out
}

/// Converts a `snake_case`, `kebab-case`, or `PascalCase` identifier to `camelCase`.
pub fn to_camel_case(input: &str) -> String {
    let pascal = to_pascal_case(input);
    let mut chars = pascal.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(pascal.len());
    for lower in first.to_lowercase() {
        out.push(lower);
    }
    out.extend(chars);
    out
}

/// Applies simple English pluralization to a lowercase word (for default resource paths).
pub fn pluralize(word: &str) -> String {
    if word.ends_with('s')
        || word.ends_with('x')
        || word.ends_with('z')
        || word.ends_with("ch")
        || word.ends_with("sh")
    {
        format!("{word}es")
    } else if let Some(stem) = word.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        format!("{stem}ies")
    } else {
        format!("{word}s")
    }
}

/// Returns `true` if `ident` is a plain TypeScript/JavaScript property name that needs no quotes.
pub fn is_plain_ts_ident(ident: &str) -> bool {
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// Formats a TypeScript interface property key, quoting it when it contains `@`, `:`, `[`, etc.
pub fn format_ts_prop_key(name: &str) -> String {
    if is_plain_ts_ident(name) {
        name.to_owned()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// Validates a Rust identifier (`[A-Za-z_][A-Za-z0-9_]*`).
pub fn is_valid_rust_ident(ident: &str) -> bool {
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_conversions() {
        assert_eq!(to_snake_case("BlogPost"), "blog_post");
        assert_eq!(to_snake_case("HTTPResponse"), "http_response");
        assert_eq!(to_kebab_case("BlogPost"), "blog-post");
        assert_eq!(to_pascal_case("Book.jsonld"), "BookJsonLd");
        assert_eq!(
            to_pascal_case("HydraCollection.Book"),
            "HydraCollectionBook"
        );
        assert_eq!(to_camel_case("get_book_collection"), "getBookCollection");
    }

    #[test]
    fn pluralization_rules() {
        assert_eq!(pluralize("book"), "books");
        assert_eq!(pluralize("category"), "categories");
        assert_eq!(pluralize("box"), "boxes");
        assert_eq!(pluralize("status"), "statuses");
        assert_eq!(pluralize("day"), "days");
    }

    #[test]
    fn ts_property_key_quoting() {
        assert_eq!(format_ts_prop_key("title"), "title");
        assert_eq!(format_ts_prop_key("@id"), "\"@id\"");
        assert_eq!(format_ts_prop_key("hydra:member"), "\"hydra:member\"");
        assert_eq!(format_ts_prop_key("order[title]"), "\"order[title]\"");
    }
}
