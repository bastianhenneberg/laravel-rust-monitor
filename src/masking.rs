//! What the monitor keeps of an error or a query: the shape, never the values. Numbers, ids, e-mail addresses,
//! quoted text and long tokens become `?`, the value after a secret's name too, and a code location loses the
//! machine's paths and the version of the crate it is in.

use std::fmt::Write as _;
use std::panic::Location;

/// How many characters of a message are kept.
pub(crate) const MESSAGE_LENGTH: usize = 200;
/// How many characters of a query are kept.
pub(crate) const SQL_LENGTH: usize = 1000;

/// Field names whose value is a secret, as browser developer tools mask them: matched anywhere in a name, ignoring case, with `-`
/// and `.` read as `_`.
const SECRETS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "authorization",
    "cookie",
    "session",
    "signature",
    "api_key",
    "apikey",
    "private_key",
    "credential",
];

/// A message with every value replaced by `?`, whitespace collapsed, at most [`MESSAGE_LENGTH`] characters.
pub(crate) fn message(text: &str) -> String {
    let unquoted = without_quoted(text, &['\'', '"', '`']);
    let mut masked = String::with_capacity(unquoted.len());
    let mut after_secret = false;
    for word in unquoted.split_whitespace() {
        if !masked.is_empty() {
            masked.push(' ');
        }
        if after_secret {
            masked.push('?');
            after_secret = is_scheme(word);
            continue;
        }
        let (word, secret_follows) = masked_word(word);
        masked.push_str(&word);
        after_secret = secret_follows;
    }
    truncated(&masked, MESSAGE_LENGTH)
}

/// A query with its literals replaced by `?`, placeholders written as `?`, lists of placeholders as `(?…)`,
/// whitespace collapsed, at most [`SQL_LENGTH`] characters.
pub(crate) fn sql(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut previous = ' ';
    while let Some(char) = chars.next() {
        match char {
            '\'' => {
                while let Some(inner) = chars.next() {
                    if inner == '\'' && chars.next_if_eq(&'\'').is_none() {
                        break;
                    }
                }
                normalized.push('?');
            }
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
                normalized.push('?');
            }
            digit if digit.is_ascii_digit() && !is_word(previous) => {
                while chars.next_if(|next| next.is_ascii_digit() || *next == '.').is_some() {}
                normalized.push('?');
            }
            space if space.is_whitespace() => {
                if !normalized.ends_with(' ') && !normalized.is_empty() {
                    normalized.push(' ');
                }
            }
            other => normalized.push(other),
        }
        previous = normalized.chars().last().unwrap_or(' ');
    }
    truncated(&collapsed_lists(normalized.trim_end()), SQL_LENGTH)
}

/// Where code ran, as `path:line`: the application's own files as the compiler names them (`src/…`), a downloaded
/// crate's as `crate/src/…` without its version, so an update keeps its errors in their groups, and other absolute
/// paths by their last three parts.
pub(crate) fn location(location: &Location<'_>) -> String {
    path_and_line(location.file(), location.line())
}

/// [`location`] for a file and line known apart, as a panic's.
pub(crate) fn path_and_line(file: &str, line: u32) -> String {
    let file = file.replace('\\', "/");
    let mut text = downloaded_crate_path(&file).unwrap_or_else(|| {
        if file.starts_with('/') {
            last_parts(&file, 3)
        } else {
            file.clone()
        }
    });
    let _ = write!(text, ":{line}");
    text
}

/// The place and message of a panic the framework caught, from its text `panic at <file>:<line>:<column>: <message>`:
/// the error type that carries them apart is private to the framework.
pub(crate) fn panic_site(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix("panic at ")?;
    let mut searched = 0;
    while let Some(found) = rest[searched..].find(": ") {
        let end = searched + found;
        let mut parts = rest[..end].rsplitn(3, ':');
        let (column, line, file) = (parts.next()?, parts.next()?, parts.next());
        if let (Some(file), Ok(line), true) = (file, line.parse(), column.parse::<u32>().is_ok()) {
            return Some((path_and_line(file, line), &rest[end + 2..]));
        }
        searched = end + 2;
    }
    None
}

fn masked_word(word: &str) -> (String, bool) {
    if let Some((name, value)) = word.split_once(['=', ':'])
        && is_secret(name)
    {
        if value.is_empty() {
            return (word.to_owned(), true);
        }
        let separator = &word[name.len()..=name.len()];
        return (format!("{name}{separator}?"), false);
    }
    if is_scheme(word) {
        return (word.to_owned(), true);
    }
    let core = word.trim_matches(|char: char| matches!(char, ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '.'));
    if !core.is_empty() && is_value(core) {
        return (word.replacen(core, "?", 1), false);
    }
    (without_digits(word), false)
}

/// Each run of digits inside a word as `?`, as in a file name with a date.
fn without_digits(word: &str) -> String {
    let mut result = String::with_capacity(word.len());
    for char in word.chars() {
        if !char.is_ascii_digit() {
            result.push(char);
        } else if !result.ends_with('?') {
            result.push('?');
        }
    }
    result
}

fn is_value(word: &str) -> bool {
    let has_digit = word.chars().any(|char| char.is_ascii_digit());
    let is_email = word
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'));
    let is_token = word.len() >= 16
        && has_digit
        && word
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_' | '+' | '/' | '='));
    let is_id = has_digit && word.chars().all(|char| char.is_ascii_hexdigit() || char == '-');
    let is_number = has_digit
        && word
            .chars()
            .all(|char| char.is_ascii_digit() || matches!(char, '.' | ',' | '-' | ':'));
    is_email || is_token || is_id || is_number
}

/// An authentication scheme of RFC 9110 §11, whose credentials follow as the next word.
fn is_scheme(word: &str) -> bool {
    word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic")
}

fn is_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace(['-', '.'], "_");
    SECRETS.iter().any(|secret| name.contains(secret))
}

fn without_quoted(text: &str, quotes: &[char]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut open: Option<char> = None;
    for char in text.chars() {
        match open {
            Some(quote) if char == quote => open = None,
            Some(_) => {}
            None if quotes.contains(&char) => {
                open = Some(char);
                result.push('?');
            }
            None => result.push(char),
        }
    }
    result
}

fn collapsed_lists(sql: &str) -> String {
    let mut result = String::with_capacity(sql.len());
    let mut rest = sql;
    while let Some(start) = rest.find("(?") {
        result.push_str(&rest[..start]);
        let list = &rest[start + 2..];
        let mut end = 0;
        while list[end..].starts_with(", ?") {
            end += 3;
        }
        if list[end..].starts_with(')') {
            result.push_str("(?…)");
            rest = &list[end + 1..];
        } else {
            result.push_str("(?");
            rest = list;
        }
    }
    result.push_str(rest);
    result
}

fn downloaded_crate_path(file: &str) -> Option<String> {
    if let Some((_, inside)) = file.split_once("/registry/src/") {
        // `index.crates.io-<hash>/<crate>-<version>/src/…`
        let (_index, inside) = inside.split_once('/')?;
        let (package, rest) = inside.split_once('/')?;
        let name = package
            .rsplit_once('-')
            .filter(|(_, version)| version.starts_with(|char: char| char.is_ascii_digit()))
            .map_or(package, |(name, _)| name);
        return Some(format!("{name}/{rest}"));
    }
    // `<repository>-<hash>/<revision>/…`
    let (_, inside) = file.split_once("/git/checkouts/")?;
    let (repository, inside) = inside.split_once('/')?;
    let (_revision, rest) = inside.split_once('/')?;
    let name = repository.rsplit_once('-').map_or(repository, |(name, _)| name);
    Some(format!("{name}/{rest}"))
}

fn last_parts(path: &str, count: usize) -> String {
    let parts: Vec<&str> = path.rsplit('/').take(count).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

fn is_word(char: char) -> bool {
    char.is_alphanumeric() || char == '_'
}

fn truncated(text: &str, length: usize) -> String {
    match text.char_indices().nth(length) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_keeps_its_shape_and_loses_its_values() {
        assert_eq!(
            message("User 42 with mail anna@example.com not found in 'Customers'"),
            "User ? with mail ? not found in ?"
        );
        assert_eq!(
            message("order 0199f3c2-5b8d-7f3e-9a16-2d4b8e0c7f53 failed: timeout after 30.5s"),
            "order ? failed: timeout after ?.?s"
        );
        assert_eq!(message("bad token ghp_abcdefgh12345678XYZ"), "bad token ?");
        assert_eq!(message("file 2026-12-05.csv is missing"), "file ?-?-?.csv is missing");
        assert_eq!(message("  spaced \n\t out  "), "spaced out");
    }

    #[test]
    fn a_secret_after_its_name_is_masked() {
        assert_eq!(
            message("login failed password=hunter2 for x"),
            "login failed password=? for x"
        );
        assert_eq!(message("api-key: abc rejected"), "api-key: ? rejected");
        assert_eq!(message("Authorization: Bearer abc.def"), "Authorization: ? ?");
        assert_eq!(message("sent Bearer abc.def"), "sent Bearer ?");
    }

    #[test]
    fn a_long_message_is_cut() {
        let long = "word ".repeat(100);

        assert_eq!(message(&long).chars().count(), MESSAGE_LENGTH + 1);
        assert!(message(&long).ends_with('…'));
    }

    #[test]
    fn a_query_keeps_its_shape_and_loses_its_literals() {
        assert_eq!(
            sql("select *  from users\n where id = $1 and status = 'it''s' and age > 18 and t1.c2 = 3.5"),
            "select * from users where id = ? and status = ? and age > ? and t1.c2 = ?"
        );
        assert_eq!(
            sql("select * from t where id in ($1, $2, $3)"),
            "select * from t where id in (?…)"
        );
        assert_eq!(
            sql("insert into t (a, b) values (?, ?)"),
            "insert into t (a, b) values (?…)"
        );
        assert_eq!(sql("select count(?) from t"), "select count(?…) from t");
    }

    #[test]
    fn a_panic_tells_where_it_happened() {
        assert_eq!(
            panic_site("panic at src/a.rs:42:9: the disk: full"),
            Some(("src/a.rs:42".to_owned(), "the disk: full"))
        );
        assert_eq!(panic_site("panic: no location"), None);
        assert_eq!(panic_site("something else"), None);
    }

    #[test]
    fn a_location_loses_the_machine_and_the_version() {
        let home = "/home/anna/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/laravel-rust-http-0.2.0/src/a.rs";
        assert_eq!(
            downloaded_crate_path(home).as_deref(),
            Some("laravel-rust-http/src/a.rs")
        );

        let git = "/home/anna/.cargo/git/checkouts/tool-0a1b2c/4d5e6f/src/lib.rs";
        assert_eq!(downloaded_crate_path(git).as_deref(), Some("tool/src/lib.rs"));

        assert_eq!(last_parts("/srv/app/build/src/main.rs", 3), "build/src/main.rs");

        let here = Location::caller();
        assert_eq!(location(here), format!("src/masking.rs:{}", here.line()));
    }
}
