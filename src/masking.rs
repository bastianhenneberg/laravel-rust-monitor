//! What the monitor keeps of an error or a query: the shape, never the values.
//!
//! Numbers, ids, e-mail addresses, quoted text and long tokens become `?`, and so does the value after a secret's
//! name. A URL keeps its scheme, host and the shape of its path, never its query; a file path keeps only its
//! extension. A code location loses the machine's paths and the version of the crate it is in.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::panic::Location;

use laravel::db::Driver;
use laravel_rust_support::is_secret_name;

/// How many characters of a message are kept.
pub(crate) const MESSAGE_LENGTH: usize = 200;
/// How many characters of a query are kept.
pub(crate) const SQL_LENGTH: usize = 1000;

/// A message with every value replaced by `?`, whitespace collapsed, at most [`MESSAGE_LENGTH`] characters. The query
/// the framework adds to a failed query's error goes: only [`sql`] knows what is text in one.
pub(crate) fn message(text: &str) -> String {
    let unquoted = without_quoted(without_query(text));
    let mut masked = String::with_capacity(unquoted.len());
    let mut next = Next::Word;
    for word in unquoted.split_whitespace() {
        if !masked.is_empty() {
            masked.push(' ');
        }
        next = match next {
            Next::Separator | Next::Secret if matches!(word, "=" | ":") => {
                masked.push_str(word);
                Next::Secret
            }
            Next::Secret => {
                masked.push('?');
                if is_scheme(word) { Next::Secret } else { Next::Word }
            }
            Next::Word | Next::Separator => {
                let (word, next) = masked_word(word);
                masked.push_str(&word);
                next
            }
        };
    }
    truncated(&masked, MESSAGE_LENGTH)
}

/// What the next word of a message is to the one before.
#[derive(Clone, Copy)]
enum Next {
    /// A word of its own.
    Word,
    /// A secret, after its name and a separator or after an authentication scheme.
    Secret,
    /// Maybe a lone `=` or `:` after a secret's name, with the secret after it.
    Separator,
}

/// A query with its literals replaced by `?`, placeholders written as `?`, lists of placeholders as `(?…)`, comments
/// gone and whitespace collapsed, at most [`SQL_LENGTH`] characters. A literal or comment that never closes reaches to
/// the end.
///
/// `driver` says what a literal is. The framework masks the same for its spans (`db.query.text`), in a function private
/// to it.
pub(crate) fn sql(text: &str, driver: Driver) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let (part, length) = sql_part(first, rest, &normalized, driver);
        match part {
            SqlPart::Value => normalized.push('?'),
            SqlPart::Space if normalized.is_empty() || normalized.ends_with(' ') => {}
            SqlPart::Space => normalized.push(' '),
            SqlPart::Shape => normalized.push_str(&rest[..length]),
        }
        rest = &rest[length..];
    }
    truncated(&collapsed_lists(normalized.trim_end()), SQL_LENGTH)
}

/// What a part of a query is to its shape.
enum SqlPart {
    /// A literal or a placeholder.
    Value,
    /// Whitespace or a comment.
    Space,
    /// A name, a keyword or an operator, kept as it is.
    Shape,
}

/// The part `rest` starts with, at its character `first`, and its length; `before` is the normalized query up to it.
fn sql_part(first: char, rest: &str, before: &str, driver: Driver) -> (SqlPart, usize) {
    let mysql = matches!(driver, Driver::MySql | Driver::MariaDb);
    let after_word = before.ends_with(is_word);
    match first {
        '\'' if driver == Driver::Postgres && ends_with_escape_prefix(before) => {
            (SqlPart::Value, escape_string_length(rest))
        }
        '\'' => (SqlPart::Value, quoted_length(rest, b'\'', mysql)),
        // Text in MySQL, a name everywhere else.
        '"' if mysql => (SqlPart::Value, quoted_length(rest, b'"', true)),
        '"' => (SqlPart::Shape, quoted_length(rest, b'"', false)),
        '`' if driver != Driver::Postgres => (SqlPart::Shape, quoted_length(rest, b'`', false)),
        '[' if driver == Driver::Sqlite => (SqlPart::Shape, rest.find(']').map_or(rest.len(), |end| end + 1)),
        '$' if rest[1..].starts_with(|next: char| next.is_ascii_digit()) => {
            (SqlPart::Value, 1 + leading(&rest[1..], |char| char.is_ascii_digit()))
        }
        // Inside a PostgreSQL name a `$` is a character like any other.
        '$' if driver == Driver::Postgres
            && !after_word
            && !before.ends_with('$')
            && let Some(length) = dollar_quoted_length(rest) =>
        {
            (SqlPart::Value, length)
        }
        digit if digit.is_ascii_digit() && !after_word => (SqlPart::Value, number_length(rest, driver)),
        space if is_space(space) => (SqlPart::Space, 1),
        _ => match comment_length(rest, driver) {
            Some(length) => (SqlPart::Space, length),
            None => (SqlPart::Shape, first.len_utf8()),
        },
    }
}

/// Whether the string after `before` is one of PostgreSQL's `E'…'`, in which a backslash escapes.
fn ends_with_escape_prefix(before: &str) -> bool {
    before
        .strip_suffix(['e', 'E'])
        .is_some_and(|before| !before.ends_with(|char| is_word(char) || char == '$'))
}

/// The length of what `quote` opens at the start of `text`, with its closing quote. A doubled quote goes on, and so
/// does one after a backslash where a backslash `escapes`.
fn quoted_length(text: &str, quote: u8, escapes: bool) -> usize {
    let bytes = text.as_bytes();
    let mut at = 1;
    while let Some(&byte) = bytes.get(at) {
        let next = bytes.get(at + 1);
        if escapes && byte == b'\\' || byte == quote && next == Some(&quote) {
            at += 2;
        } else if byte == quote {
            return at + 1;
        } else {
            at += 1;
        }
    }
    text.len()
}

/// The length of the PostgreSQL string `E'…'` whose first quote starts `text`. Like every string there it goes on in
/// the next quotes when a line break lies between, and a backslash still escapes in them.
fn escape_string_length(text: &str) -> usize {
    let mut length = quoted_length(text, b'\'', true);
    while let Some(gap) = continuation_gap(&text[length..]) {
        length += gap + quoted_length(&text[length + gap..], b'\'', true);
    }
    length
}

/// The length of the whitespace and `-- …` comments at the start of `text`, if they hold a line break and a quote
/// follows them.
fn continuation_gap(text: &str) -> Option<usize> {
    let mut gap = 0;
    loop {
        gap += leading(&text[gap..], is_space);
        if !text[gap..].starts_with("--") {
            break;
        }
        gap += line_length(&text[gap..], Driver::Postgres);
    }
    (text[gap..].starts_with('\'') && text[..gap].contains(['\n', '\r'])).then_some(gap)
}

/// The length of the PostgreSQL string `$$…$$` or `$tag$…$tag$` at the start of `text`, if one starts there.
fn dollar_quoted_length(text: &str) -> Option<usize> {
    let tag = leading(&text[1..], is_word);
    let inside = text[1 + tag..].strip_prefix('$')?;
    let quote = &text[..text.len() - inside.len()];
    let end = inside.find(quote).map_or(text.len(), |end| 2 * quote.len() + end);
    Some(end)
}

/// The length of the number at the start of `text`: `42`, `1_000`, `3.5`, `1.5e-7`, `0xFF`, `0o17`, `0b101`, and
/// PostgreSQL's `0x_FF` and `1e1_0`. What follows it stays, as in MySQL's names that start with digits.
fn number_length(text: &str, driver: Driver) -> usize {
    let radix = match text.as_bytes() {
        [b'0', b'x' | b'X', ..] => 16,
        [b'0', b'o' | b'O', ..] => 8,
        [b'0', b'b' | b'B', ..] => 2,
        _ => 10,
    };
    let postgres = driver == Driver::Postgres;
    if radix != 10 {
        let digits = &text[2..];
        let first = if postgres {
            digits.strip_prefix('_').unwrap_or(digits)
        } else {
            digits
        };
        if first.starts_with(|digit: char| digit.is_digit(radix)) {
            return 2 + leading(digits, |char| char.is_digit(radix) || char == '_');
        }
    }
    let mantissa = digits_length(text, |char| matches!(char, '.' | '_'));
    let exponent = text[mantissa..].strip_prefix(['e', 'E']).map_or(0, |exponent| {
        let sign = usize::from(exponent.starts_with(['+', '-']));
        match digits_length(&exponent[sign..], |char| postgres && char == '_') {
            0 => 0,
            digits => 1 + sign + digits,
        }
    });
    mantissa + exponent
}

/// The length of the digits at the start of `text` with what may stand `between` them, without underscores at the end.
fn digits_length(text: &str, between: impl Fn(char) -> bool) -> usize {
    let digits = leading(text, |char| char.is_ascii_digit() || between(char));
    text[..digits].trim_end_matches('_').len()
}

/// The length of the comment at the start of `text`, if one starts there: `-- …`, `/* … */`, and MySQL's `# …`.
fn comment_length(text: &str, driver: Driver) -> Option<usize> {
    let mysql = matches!(driver, Driver::MySql | Driver::MariaDb);
    if text.starts_with("/*") {
        let length = block_comment_length(text, driver == Driver::Postgres);
        // MySQL runs what `/*! … */` holds, or skips it, by its version. Then a quote or a comment inside opens or
        // doesn't, and so nothing after it can be told apart.
        let runs = mysql && (text.starts_with("/*!") || text.starts_with("/*M!"));
        let inside = &text[2..length];
        let is_unclear =
            runs && (inside.contains(['\'', '"', '`', '#']) || inside.contains("--") || inside.contains("/*"));
        return Some(if is_unclear { text.len() } else { length });
    }
    let to_end_of_line = match text.strip_prefix("--") {
        // `5--3` subtracts in MySQL: a comment has whitespace or a control character after its dashes there.
        Some(after) => {
            !mysql || after.is_empty() || after.starts_with(|char: char| char == ' ' || char.is_ascii_control())
        }
        None => mysql && text.starts_with('#'),
    };
    to_end_of_line.then(|| line_length(text, driver))
}

/// The length of `text` up to its first line break, which a lone `\r` is in PostgreSQL only.
fn line_length(text: &str, driver: Driver) -> usize {
    text.find(|char| char == '\n' || char == '\r' && driver == Driver::Postgres)
        .unwrap_or(text.len())
}

/// The length of the comment `/* … */` at the start of `text`, which holds others where comments nest.
fn block_comment_length(text: &str, nests: bool) -> usize {
    let mut at = 2;
    let mut open = 1;
    while let Some(sign) = text[at..].find(['*', '/']) {
        at += sign;
        if text[at..].starts_with("*/") {
            at += 2;
            open -= 1;
            if open == 0 {
                return at;
            }
        } else if nests && text[at..].starts_with("/*") {
            at += 2;
            open += 1;
        } else {
            at += 1;
        }
    }
    text.len()
}

/// The length of the start of `text` whose characters all are `wanted`.
fn leading(text: &str, wanted: impl Fn(char) -> bool) -> usize {
    text.find(|char| !wanted(char)).unwrap_or(text.len())
}

/// Where code ran, as `path:line`: the application's own files as the compiler names them (`src/…`), a downloaded
/// crate's as `crate/src/…` without its version, so an update keeps its errors in their groups, and other absolute
/// paths from their last `src` folder on, or by their file name alone, which never names the machine's user.
pub(crate) fn location(location: &Location<'_>) -> String {
    path_and_line(location.file(), location.line())
}

/// [`location`] for a file and line known apart, as a panic's.
pub(crate) fn path_and_line(file: &str, line: u32) -> String {
    let file = file.replace('\\', "/");
    let mut text = downloaded_crate_path(&file).unwrap_or_else(|| {
        if file.starts_with('/') {
            from_last_src(&file)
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

/// A word with its value masked, and what the next word is to it.
fn masked_word(word: &str) -> (String, Next) {
    if let Some(url) = masked_url(word) {
        return (url, Next::Word);
    }
    if let Some(path) = masked_path(word) {
        return (path, Next::Word);
    }
    // Before the names: `Bearer` names a secret too, but its credentials follow without a separator, so the next word
    // is the secret, not a separator.
    if is_scheme(word) {
        return (word.to_owned(), Next::Secret);
    }
    if is_secret_name(word) && !word.contains(['=', ':']) {
        return (word.to_owned(), Next::Separator);
    }
    if let Some((name, value)) = word.split_once(['=', ':'])
        && is_secret_name(name)
    {
        if value.is_empty() {
            return (word.to_owned(), Next::Secret);
        }
        let separator = &word[name.len()..=name.len()];
        return (format!("{name}{separator}?"), Next::Word);
    }
    let core = word.trim_matches(|char: char| matches!(char, ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '.'));
    if !core.is_empty() && is_value(core) {
        return (word.replacen(core, "?", 1), Next::Word);
    }
    (without_digits(word), Next::Word)
}

/// A URL as its scheme, host and path with each segment that is a value as `?`; its query and fragment go, as they
/// carry tokens and addresses.
fn masked_url(word: &str) -> Option<String> {
    let start = word.find("://")?;
    let opening = &word[..word[..start]
        .rfind(|char: char| !char.is_ascii_alphanumeric())
        .map_or(0, |at| at + 1)];
    let url = &word[opening.len()..];
    let end = url.find(['?', '#', ')', ']', ',', ';', '>']).unwrap_or(url.len());
    let closing = url[end..].trim_start_matches(|char: char| !matches!(char, ')' | ']' | ',' | ';' | '>'));
    let (scheme, rest) = url[..end].split_once("://")?;
    let mut masked = format!("{opening}{scheme}://");
    let mut parts = rest.split('/');
    let host = parts.next().unwrap_or_default();
    masked.push_str(if host.contains('@') || is_value(host) {
        "?"
    } else {
        host
    });
    for segment in parts {
        masked.push('/');
        masked.push_str(if is_value(segment) { "?" } else { segment });
    }
    masked.push_str(closing);
    Some(masked)
}

/// A file path as `?` with its extension, such as `?.csv`: its folders name people and customers. Absolute paths,
/// paths from the home folder or the current one, and relative paths that are clearly paths: three parts or more, or
/// a file with an extension. Two parts without one, such as `text/html` or `and/or`, stay.
fn masked_path(word: &str) -> Option<String> {
    let path = word.trim_end_matches([',', ';', ')', ']', '.', ':']);
    let parts = path.split(['/', '\\']).filter(|part| !part.is_empty()).count();
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let extension = file
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| !extension.is_empty() && extension.chars().all(char::is_alphanumeric));
    let anchored =
        path.starts_with(['/', '.', '~']) || path.get(1..3).is_some_and(|drive| drive == ":\\" || drive == ":/");
    let relative = path.contains(['/', '\\']) && (parts >= 3 || extension.is_some());
    if parts < 2 || !(anchored || relative) {
        return None;
    }
    let mut masked = extension.map_or_else(|| "?".to_owned(), |extension| format!("?.{extension}"));
    masked.push_str(&word[path.len()..]);
    Some(masked)
}

/// A type's name as the standard library spells it: `core::…` and `alloc::…` as `std::…`, which the toolchain may
/// otherwise change between versions.
pub(crate) fn type_name(name: &str) -> String {
    let mut spelled = String::with_capacity(name.len());
    let mut rest = name;
    while !rest.is_empty() {
        let at_word = !spelled.ends_with(|char: char| char.is_alphanumeric() || char == '_');
        if at_word && let Some(after) = rest.strip_prefix("core::").or_else(|| rest.strip_prefix("alloc::")) {
            spelled.push_str("std::");
            rest = after;
            continue;
        }
        let mut chars = rest.chars();
        if let Some(char) = chars.next() {
            spelled.push(char);
        }
        rest = chars.as_str();
    }
    spelled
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
        && word
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_' | '+' | '/' | '='))
        && (has_digit || word.len() >= 28 || word.len() >= 20 && has_capitals_in_a_row(word, 3));
    let is_id = has_digit && word.chars().all(|char| char.is_ascii_hexdigit() || char == '-');
    let is_number = has_digit
        && word
            .chars()
            .all(|char| char.is_ascii_digit() || matches!(char, '.' | ',' | '-' | ':'));
    is_email || is_token || is_id || is_number
}

/// Whether `word` has `count` capitals in a row, which a token has and a word in CamelCase rarely does.
fn has_capitals_in_a_row(word: &str, count: usize) -> bool {
    word.as_bytes()
        .windows(count)
        .any(|letters| letters.iter().all(u8::is_ascii_uppercase))
}

/// An authentication scheme of RFC 9110 §11, whose credentials follow as the next word.
fn is_scheme(word: &str) -> bool {
    word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic")
}

/// `text` up to the `(Connection: …, Driver: …, SQL: …)` the framework ends a failed query's error with.
fn without_query(text: &str) -> &str {
    text.match_indices(" (Connection: ")
        .find(|(at, _)| {
            text[*at..]
                .split_once(", Driver: ")
                .is_some_and(|(_, rest)| rest.contains(", SQL: "))
        })
        .map_or(text, |(at, _)| &text[..at])
}

/// `text` with everything in quotes as `?`, a quote that never closes reaching to the end.
///
/// An apostrophe in a word or after one, as in `can't`, `O'Brien` and `the customers' orders`, is no quote, unless the
/// next quote closes one, as in `column'Anna Schmidt'`: what stands between the two goes then, even where both were
/// apostrophes.
fn without_quoted(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut from = 0;
    while let Some((at, quote)) = quotes(text, from).next() {
        result.push_str(&text[from..at]);
        from = if opens_quote(text, at) {
            result.push('?');
            quotes(text, at + 1)
                .find(|&(end, char)| char == quote && !is_within_word(text, end))
                .map_or(text.len(), |(end, _)| end + 1)
        } else {
            let next = quotes(text, at + 1).find(|&(next, _)| opens_quote(text, next) || !is_within_word(text, next));
            match next {
                Some((end, _)) if !opens_quote(text, end) => {
                    result.push('?');
                    end + 1
                }
                _ => {
                    let next = next.map_or(text.len(), |(next, _)| next);
                    result.push_str(&text[at..next]);
                    next
                }
            }
        };
    }
    result.push_str(&text[from..]);
    result
}

/// The quotes in `text` from `from` on, apostrophes among them, each with where it stands.
fn quotes(text: &str, from: usize) -> impl Iterator<Item = (usize, char)> {
    text[from..]
        .match_indices(['\'', '"', '`'])
        .filter_map(move |(at, quote)| Some((from + at, quote.chars().next()?)))
}

/// Whether the quote at `at` can only open one: every quote but an apostrophe after a word.
fn opens_quote(text: &str, at: usize) -> bool {
    let before = &text[..at];
    !text[at..].starts_with('\'') || !before.ends_with(is_word) || ends_with_text_prefix(before)
}

/// Whether the quote at `at` is an apostrophe with a word's characters on both sides.
fn is_within_word(text: &str, at: usize) -> bool {
    text[..at].ends_with(is_word)
        && text[at..]
            .strip_prefix('\'')
            .is_some_and(|after| after.starts_with(is_word))
}

/// Whether a quote after `text` opens a literal such as SQL's `E'…'` and `N'…'` or `b'…'`, for all that a letter stands
/// before it.
fn ends_with_text_prefix(text: &str) -> bool {
    text.strip_suffix(|char: char| matches!(char.to_ascii_lowercase(), 'b' | 'e' | 'n' | 'r' | 'u' | 'x'))
        .is_some_and(|before| !before.ends_with(is_word))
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

fn from_last_src(path: &str) -> String {
    match path.rfind("/src/") {
        Some(at) => {
            let before = &path[..at];
            let folder = before.rsplit('/').next().unwrap_or_default();
            format!("{folder}{}", &path[at..])
        }
        None => path.rsplit('/').next().unwrap_or_default().to_owned(),
    }
}

/// Whether `char` is whitespace to a database. Beyond ASCII none is: a no-break space is part of a name.
fn is_space(char: char) -> bool {
    char.is_ascii_whitespace() || char == '\u{b}'
}

/// Whether `char` can stand in a name without quotes: the databases take every character beyond ASCII.
fn is_word(char: char) -> bool {
    char.is_ascii_alphanumeric() || char == '_' || !char.is_ascii()
}

/// `text` cut to `length` characters with `…` after them, borrowed when it is short enough.
pub(crate) fn bounded(text: &str, length: usize) -> Cow<'_, str> {
    if text.len() <= length {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(truncated(text, length))
    }
}

/// `text` cut to `length` characters with `…` after them.
pub(crate) fn truncated(text: &str, length: usize) -> String {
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
    fn an_apostrophe_in_a_word_quotes_nothing() {
        for (text, masked) in [
            ("can't find customer 'Anna Schmidt'", "can't find customer ?"),
            ("the customers' account 'Anna Schmidt'", "the customers' account ?"),
            ("no customer 'Anna O'Brien' here", "no customer ? here"),
            ("no customer 'Anna'; it's 'Bob'", "no customer ?; it's ?"),
            ("no customer='Anna Schmidt', ('Bob')", "no customer=?, (?)"),
            ("near E'Anna Schmidt' and b'Bob'", "near E? and b?"),
            ("the user 'Anna Schmidt", "the user ?"),
            (
                "the customers' invoice isn't O'Brien's",
                "the customers' invoice isn't O'Brien's",
            ),
        ] {
            assert_eq!(message(text), masked, "{text}");
        }
    }

    #[test]
    fn a_quote_right_after_a_word_is_masked_when_it_closes() {
        for (text, masked) in [
            ("no column'Anna Schmidt'", "no column?"),
            ("no column'Anna O'Brien' here", "no column? here"),
            ("no column'.env' or ' Bob'", "no column? or ?"),
            ("cast date'Anna Schmidt' to 'Bob'", "cast date? to ?"),
            // Two apostrophes read like a quote: what stands between them goes rather than stay by mistake.
            ("can't read the customers' orders", "can? orders"),
            // What opens a quote never closes one: the value after it would stay.
            ("can't cast E'.env'", "can't cast E?"),
            (r#"can't read "the users' file""#, "can't read ?"),
        ] {
            assert_eq!(message(text), masked, "{text}");
        }
    }

    #[test]
    fn a_failed_querys_message_loses_the_query() {
        assert_eq!(
            message(r"no such table: posts (Connection: primary, Driver: MySQL, SQL: select 'it\'s', secret (a) # x)"),
            "no such table: posts"
        );
        assert_eq!(
            message("lost (Connection: reset), 'Anna' waits"),
            "lost (Connection: reset), ? waits"
        );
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
        assert_eq!(message("wrong otp=abcdef"), "wrong otp=?");
        assert_eq!(message("bad privateKey: abc"), "bad privateKey: ?");
        assert_eq!(
            message("duplicate key value violates unique constraint"),
            "duplicate key value violates unique constraint"
        );
    }

    #[test]
    fn a_secret_after_its_name_and_a_lone_separator_is_masked() {
        assert_eq!(message("login failed password = hunter2"), "login failed password = ?");
        assert_eq!(message("bad token: abc"), "bad token: ?");
        assert_eq!(message("the password was wrong"), "the password was wrong");
    }

    #[test]
    fn a_url_keeps_its_host_and_path_and_loses_its_query() {
        assert_eq!(
            message("error sending request for url (https://api.example.com/v1/charge?api_token=abcDEFghi&email=x)"),
            "error sending request for url (https://api.example.com/v1/charge)"
        );
        assert_eq!(
            message("GET https://shop.example.com/orders/48151623/items failed"),
            "GET https://shop.example.com/orders/?/items failed"
        );
        assert_eq!(message("via https://anna:secret@example.com/x"), "via https://?/x");
    }

    #[test]
    fn a_file_path_keeps_only_its_extension() {
        assert_eq!(
            message("No such file or directory (os error 2): /home/anna/projects/kunde-mueller/export.csv"),
            "No such file or directory (os error ?): ?.csv"
        );
        assert_eq!(
            message("cannot open C:\\Users\\anna\\notes, retrying"),
            "cannot open ?, retrying"
        );
        assert_eq!(message("route /users/{user} failed"), "route ? failed");
        assert_eq!(
            message("cannot read ./storage/app/kunde-mueller/x.pdf"),
            "cannot read ?.pdf"
        );
        assert_eq!(message("missing storage/kunde-mueller.pdf"), "missing ?.pdf");
        assert_eq!(
            message("expected text/html and/or json"),
            "expected text/html and/or json"
        );
    }

    #[test]
    fn a_token_without_digits_is_masked_and_a_long_name_is_not() {
        assert_eq!(
            message("invalid token abcdefghijklmnopqrstuvwxyzABCDEF"),
            "invalid token ?"
        );
        assert_eq!(
            message("got DeserializationError here"),
            "got DeserializationError here"
        );
    }

    #[test]
    fn what_already_went_well_stays_masked() {
        for (input, leak) in [
            ("mail to <anna@example.com> failed", "anna"),
            ("mailto:anna@example.com bounced", "anna"),
            ("from 192.168.10.20 refused", "192"),
            ("Authorization: Bearer eyJhbGciOi.eyJzdWIi.sig", "eyJ"),
            ("uuid 0199f3c2-5b8d-7f3e-9a16-2d4b8e0c7f53", "0199"),
            ("hash deadbeefcafebabe0123456789abcdef", "deadbeef"),
            ("secret_key=abc def", "abc"),
            ("customer \"Anna Schmidt\" missing", "Anna"),
            ("cookie: laravel_session=abc123", "abc"),
        ] {
            let masked = message(input);
            assert!(!masked.contains(leak), "{input} -> {masked}");
        }
    }

    #[test]
    fn a_type_is_spelled_as_the_standard_library_names_it() {
        assert_eq!(type_name("core::io::error::Error"), "std::io::error::Error");
        assert_eq!(
            type_name("app::Wrapper<alloc::string::String, mycore::X>"),
            "app::Wrapper<std::string::String, mycore::X>"
        );
    }

    #[test]
    fn a_long_message_is_cut() {
        let long = "word ".repeat(100);

        assert_eq!(message(&long).chars().count(), MESSAGE_LENGTH + 1);
        assert!(message(&long).ends_with('…'));
    }

    #[test]
    fn a_query_keeps_its_shape_and_loses_its_literals() {
        for driver in [Driver::Postgres, Driver::MySql, Driver::MariaDb, Driver::Sqlite] {
            for (query, shape) in [
                (
                    "select *  from users\n where id = $1 and status = 'it''s' and age > 18 and t1.c2 = 3.5",
                    "select * from users where id = ? and status = ? and age > ? and t1.c2 = ?",
                ),
                (
                    "select * from t where id in ($1, $2, $3)",
                    "select * from t where id in (?…)",
                ),
                ("insert into t (a, b) values (?, ?)", "insert into t (a, b) values (?…)"),
                ("select count(?) from t", "select count(?…) from t"),
                ("select 'Müller', x'ff', 5 - 3", "select ?, x?, ? - ?"),
                ("select 0xC0FFEE, 1.5e10, 2E-7, .5", "select ?, ?, ?, .?"),
                ("select 0b101, 0o17, 0b_x", "select ?, ?, ?b_x"),
                ("select * from 2024_orders", "select * from ?_orders"),
                ("select 'never closed, 1", "select ?"),
            ] {
                assert_eq!(sql(query, driver), shape, "{driver:?}: {query}");
            }
        }
    }

    /// The names a query is recognized by: a quote or a comment sign in one starts nothing.
    #[test]
    fn a_query_keeps_its_quoted_names() {
        use Driver::{MariaDb, MySql, Postgres, Sqlite};

        for (drivers, query, shape) in [
            (
                &[Postgres, Sqlite][..],
                r#"select "o"."total 2024" from "it's -- 1" as "o" where "o"."a""b" = 'secret'"#,
                r#"select "o"."total 2024" from "it's -- 1" as "o" where "o"."a""b" = ?"#,
            ),
            (
                &[MySql, MariaDb, Sqlite],
                "select `o`.`total 2024` from `it's # 1` as `o` where `o`.`a``b` = 'secret'",
                "select `o`.`total 2024` from `it's # 1` as `o` where `o`.`a``b` = ?",
            ),
            (
                &[Sqlite],
                "select [it's], [a\"b] from t where c = 'secret'",
                "select [it's], [a\"b] from t where c = ?",
            ),
            (
                &[Postgres],
                "select a$b$c, a$$b$c, data #>> $1, tags @> '{secret}'::text[] from t",
                "select a$b$c, a$$b$c, data #>> ?, tags @> ?::text[] from t",
            ),
        ] {
            for driver in drivers {
                assert_eq!(sql(query, *driver), shape, "{driver:?}: {query}");
            }
        }
    }

    #[test]
    fn a_query_loses_the_literals_only_its_database_knows() {
        use Driver::{MariaDb, MySql, Postgres, Sqlite};

        for (drivers, query, shape) in [
            // A backslash escapes the quote after it, and double quotes hold text.
            (
                &[MySql, MariaDb][..],
                r"select * from t where a = 'it\'s secret' and b = 'c:\\' and c = 'secret'",
                "select * from t where a = ? and b = ? and c = ?",
            ),
            (
                &[MySql, MariaDb],
                r#"select * from t where a = "it's secret" and b = "a \"secret\"" and c = "a ""secret""""#,
                "select * from t where a = ? and b = ? and c = ?",
            ),
            // Only in an `E` string does one there; in every other string it is a character.
            (
                &[Postgres],
                r"select E'it\'s secret', e'\\', 'secret'",
                "select E?, e?, ?",
            ),
            (&[Postgres, Sqlite], r"select 'c:\', 'secret'", "select ?, ?"),
            (&[Postgres], r"select type'c:\', 'secret'", "select type?, ?"),
            (
                &[Postgres],
                "select $$it's secret$$, $a1$a $$ secret $b$ $a1$, $é$secret$é$, 'secret'",
                "select ?, ?, ?, ?",
            ),
            (&[Postgres], "select $$secret", "select ?"),
            (&[Postgres], "select $🦀$it's secret$🦀$, 1", "select ?, ?"),
            // An underscore may stand between the digits, and right after what starts a number of another base.
            (
                &[Postgres],
                "select 0x_DEADBEEF, 0o_17, 0b_101, 1.5e1_0, 1e5_",
                "select ?, ?, ?, ?, ?_",
            ),
            (&[MySql, MariaDb], "select 0x_ff", "select ?x_ff"),
            // An `E` string goes on after a line break, and with it its backslashes.
            (
                &[Postgres],
                "select E'it' -- it's\n '\\'s secret'\r'\\'secret', 'secret'",
                "select E?, ?",
            ),
            (&[Postgres], "select E'it'\u{b}\n'\\'s secret'", "select E?"),
            (&[Postgres], "select E'a\\\\' 'secret'", "select E? ?"),
            // A no-break space belongs to the name, and so does the `$$` after it.
            (
                &[Postgres],
                "select 1 as a\u{a0}$$, 'it$$ secret'",
                "select ? as a\u{a0}$$, ?",
            ),
        ] {
            for driver in drivers {
                assert_eq!(sql(query, *driver), shape, "{driver:?}: {query}");
            }
        }
    }

    #[test]
    fn a_query_loses_its_comments() {
        use Driver::{MariaDb, MySql, Postgres, Sqlite};

        for (drivers, query, shape) in [
            (
                &[Postgres, MySql, MariaDb, Sqlite][..],
                "select a -- don't tell anna\nfrom t /* user's 42 */ where b = 'secret' -- anna",
                "select a from t where b = ?",
            ),
            (
                &[Postgres, MySql, MariaDb, Sqlite],
                "select/* anna */a from t /* anna",
                "select a from t",
            ),
            (
                &[MySql, MariaDb],
                "select a # don't\nfrom t where b = 'secret'",
                "select a from t where b = ?",
            ),
            (
                &[Postgres],
                "select a -- anna\r, 'x\n secret' from t",
                "select a , ? from t",
            ),
            (&[MySql, MariaDb], "select a --\u{1} don't\n, 'secret'", "select a , ?"),
            // What the server runs or skips by its version: a quote in it may open a text.
            (
                &[MySql, MariaDb],
                "select /*!50000 a, */ 'secret' from t",
                "select ? from t",
            ),
            (
                &[MySql, MariaDb],
                "select a /*!50000 , '*/ secret' */ from t",
                "select a",
            ),
            (
                &[MySql, MariaDb],
                "select a /*M!100000 , '*/ secret' */ from t",
                "select a",
            ),
            (
                &[MySql, MariaDb],
                "select a /*!50000 # */ it's\n , 'secret' */ from t",
                "select a",
            ),
            (
                &[MySql, MariaDb],
                "select a /*!50000 -- */ it's\n , 'secret' */ from t",
                "select a",
            ),
            (
                &[MySql, MariaDb],
                "select a /*!99999 /* b */ # */, 'it\n secret' from t",
                "select a",
            ),
            (&[MySql, MariaDb], "select a /*!50000 , b */ from t", "select a from t"),
            // Two minus signs, as no space follows them.
            (
                &[MySql, MariaDb],
                "select a--1 from t where b = 'secret'",
                "select a--? from t where b = ?",
            ),
            // PostgreSQL's comments nest, the others' end at the first `*/`.
            (
                &[Postgres],
                "select a /* x /* y */ don't */ from t where b = 'secret'",
                "select a from t where b = ?",
            ),
            (
                &[MySql, MariaDb, Sqlite],
                "select a /* x /* y */ from t where b = 'secret'",
                "select a from t where b = ?",
            ),
        ] {
            for driver in drivers {
                assert_eq!(sql(query, *driver), shape, "{driver:?}: {query}");
            }
        }
    }

    #[test]
    fn a_long_query_is_cut_after_its_literals_are_gone() {
        let long = sql(
            &format!("select '{}', {}", "secret".repeat(500), "a, ".repeat(500)),
            Driver::MySql,
        );

        assert!(long.starts_with("select ?, a, a, "));
        assert_eq!(long.chars().count(), SQL_LENGTH + 1);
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

        assert_eq!(path_and_line("/srv/app/build/src/main.rs", 3), "build/src/main.rs:3");
        assert_eq!(path_and_line("/home/anna/main.rs", 3), "main.rs:3");

        let here = Location::caller();
        assert_eq!(location(here), format!("src/masking.rs:{}", here.line()));
    }
}
