//! Terminal presentation primitives for the report formatters.

#[cfg(test)]
use std::borrow::Cow;
use std::env;

use icu_properties::{CodePointMapData, props::GeneralCategory};
use unicode_segmentation::UnicodeSegmentation;

use crate::formatters::trim_report_end;
use oxstyle::strip_terminal_sequences;

/// Width assumed for a terminal whose reported width is unknown.
pub const ASSUMED_COLUMNS: usize = 80;

/// The terminal facts the formatters branch on.
///
/// Injecting them keeps [`crate::format::render`] free of global state and lets
/// tests pin every branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    /// Whether standard output is a terminal, which gates hyperlinks, the
    /// message wrapping and colour auto-detection.
    pub stdout_is_tty: bool,
    /// Terminal width in columns. The string formatter never wraps narrower
    /// than [`ASSUMED_COLUMNS`], so a smaller value only lowers the ceiling.
    pub columns: usize,
    /// Whether OSC 8 hyperlinks may be emitted.
    pub hyperlinks: bool,
    /// Whether the Unicode symbol set may be used.
    pub unicode: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            stdout_is_tty: false,
            columns: ASSUMED_COLUMNS,
            hyperlinks: false,
            unicode: true,
        }
    }
}

impl Terminal {
    /// Probes the real process: standard output, the terminal size and the
    /// environment variables the two support checks read.
    ///
    /// This is the only place in the module that touches global state
    /// (besides colour auto-detection), and it is called once per CLI run
    /// rather than per render.
    #[must_use]
    pub fn detect() -> Self {
        use std::io::IsTerminal;
        let stdout_is_tty = std::io::stdout().is_terminal();
        Self {
            stdout_is_tty,
            columns: terminal_size::terminal_size()
                .map_or(ASSUMED_COLUMNS, |(width, _)| usize::from(width.0)),
            hyperlinks: hyperlink_supported(stdout_is_tty),
            unicode: unicode_supported(),
        }
    }
}

/// Whether ANSI styling is forced on, forced off, or detected from the
/// environment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorChoice {
    /// Style when standard output is a terminal that supports colour, or
    /// when `FORCE_COLOR` is set.
    #[default]
    Auto,
    Always,
    Never,
}

impl From<bool> for ColorChoice {
    fn from(enabled: bool) -> Self {
        if enabled { Self::Always } else { Self::Never }
    }
}

/// A foreground colour or text style used by the report formatters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ink {
    Red,
    Yellow,
    Green,
    Blue,
    Dim,
    Underline,
}

/// Reads an environment variable with invalid UTF-8 replaced by `U+FFFD`;
/// `None` when the variable is absent.
fn process_env(key: &str) -> Option<String> {
    env::var_os(key).map(|value| value.to_string_lossy().into_owned())
}

/// Whether ANSI styling is emitted for a terminal.
///
/// An explicit choice always wins. Auto-detection honours `FORCE_COLOR`
/// even when standard output is not a terminal, and otherwise requires a
/// terminal with colour support.
#[must_use]
pub(super) fn use_color(choice: ColorChoice, stdout_is_tty: bool) -> bool {
    use_color_with(choice, stdout_is_tty, cfg!(windows), &process_env)
}

/// [`use_color`] with injected platform and environment, for tests and conformance.
#[must_use]
pub(super) fn use_color_with(
    choice: ColorChoice,
    stdout_is_tty: bool,
    is_windows: bool,
    get: &dyn Fn(&str) -> Option<String>,
) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            (get("FORCE_COLOR").is_some() || stdout_is_tty) && supports_color_depth(is_windows, get)
        }
    }
}

/// Providers whose mere presence under `CI` selects 256 colours.
const CI_PROVIDERS: &[&str] = &[
    "APPVEYOR",
    "BUILDKITE",
    "CIRCLECI",
    "DRONE",
    "GITHUB_ACTIONS",
    "GITEA_ACTIONS",
    "GITLAB_CI",
    "TRAVIS",
];

/// Lower-cased `TERM` values that advertise more than two colours.
const TERM_ENVS: &[&str] = &[
    "eterm",
    "cons25",
    "console",
    "cygwin",
    "dtterm",
    "gnome",
    "hurd",
    "jfbterm",
    "konsole",
    "kterm",
    "mlterm",
    "mosh",
    "putty",
    "st",
    "rxvt-unicode-24bit",
    "terminator",
    "xterm-kitty",
];

/// Whether the environment advertises more than two colours.
///
/// The probes run in a fixed order and the first decisive one wins:
/// `FORCE_COLOR`, the two-colour switches, Windows, `TMUX`, TeamCity, CI
/// providers, `TEAMCITY_VERSION`, known terminal programs, `COLORTERM` and
/// finally `TERM`.
///
/// The environment is injected so the decision table can be tested without
/// mutating the process environment.
fn supports_color_depth(is_windows: bool, get: &dyn Fn(&str) -> Option<String>) -> bool {
    let truthy = |key: &str| get(key).is_some_and(|value| !value.is_empty());

    if let Some(force) = get("FORCE_COLOR") {
        return matches!(force.as_str(), "" | "1" | "true" | "2" | "3");
    }
    if truthy("NODE_DISABLE_COLORS") || truthy("NO_COLOR") || get("TERM").as_deref() == Some("dumb")
    {
        return false;
    }
    // Every supported Windows 10+ console reports more than 16 colours, so
    // the platform check is enough here.
    if is_windows {
        return true;
    }
    if truthy("TMUX") {
        return true;
    }
    // A present but empty variable still identifies the build environment.
    if get("TF_BUILD").is_some() && get("AGENT_NAME").is_some() {
        return true;
    }
    if get("CI").is_some() {
        return CI_PROVIDERS.iter().any(|sign| get(sign).is_some())
            || get("CI_NAME").as_deref() == Some("codeship");
    }
    if let Some(version) = get("TEAMCITY_VERSION") {
        return is_teamcity_version(&version);
    }
    if matches!(
        get("TERM_PROGRAM").as_deref(),
        Some("iTerm.app" | "HyperTerm" | "MacTerm" | "Apple_Terminal")
    ) {
        return true;
    }
    if matches!(get("COLORTERM").as_deref(), Some("truecolor" | "24bit")) {
        return true;
    }
    if let Some(term) = get("TERM").filter(|term| !term.is_empty()) {
        if term.contains("truecolor") || term.starts_with("xterm-256") {
            return true;
        }
        let lowered = term.to_lowercase();
        if TERM_ENVS.contains(&lowered.as_str()) || term_supports_color(&lowered) {
            return true;
        }
    }
    truthy("COLORTERM")
}

/// Whether a lower-cased `TERM` name matches a known colour-capable family.
fn term_supports_color(term: &str) -> bool {
    if term.contains("ansi")
        || term.contains("color")
        || term.contains("linux")
        || term.contains("direct")
    {
        return true;
    }
    if ["rxvt", "screen", "xterm", "vt100", "vt220"]
        .iter()
        .any(|prefix| term.starts_with(prefix))
    {
        return true;
    }
    let Some(rest) = term.strip_prefix("con") else {
        return false;
    };
    let bytes = rest.as_bytes();
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    bytes.get(digits) == Some(&b'x')
        && bytes
            .get(digits + 1)
            .is_some_and(|byte| byte.is_ascii_digit())
}

/// Whether a `TEAMCITY_VERSION` value is at least version 9.1 or a
/// two-digit major version.
fn is_teamcity_version(version: &str) -> bool {
    if let Some(rest) = version.strip_prefix("9.") {
        let bytes = rest.as_bytes();
        let zeros = bytes.iter().take_while(|byte| **byte == b'0').count();
        let rest = &bytes[zeros..];
        if matches!(rest.first(), Some(b'1'..=b'9')) {
            let mut index = 1;
            while rest.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
                index += 1;
            }
            if rest.get(index) == Some(&b'.') {
                return true;
            }
        }
    }
    let digits = version
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    digits >= 2 && version.as_bytes().get(digits) == Some(&b'.')
}

/// The SGR open and close sequences for an [`Ink`].
const fn sgr(ink: Ink) -> (&'static str, &'static str) {
    match ink {
        Ink::Red => ("\u{1b}[31m", "\u{1b}[39m"),
        Ink::Yellow => ("\u{1b}[33m", "\u{1b}[39m"),
        Ink::Green => ("\u{1b}[32m", "\u{1b}[39m"),
        Ink::Blue => ("\u{1b}[34m", "\u{1b}[39m"),
        Ink::Dim => ("\u{1b}[2m", "\u{1b}[22m"),
        Ink::Underline => ("\u{1b}[4m", "\u{1b}[24m"),
    }
}

/// Wraps `text` in the SGR open/close pair for `ink`.
///
/// The wrap is one-shot and never looks inside `text`: a nested `paint`
/// leaves the inner close code in place rather than re-opening the outer
/// style. Codes are literal so output matches Stylelint byte for byte:
/// `39` closes the four colours, `22` closes dim and `24` closes underline.
#[cfg(test)]
#[must_use]
pub(super) fn paint(ink: Ink, text: &str, color: bool) -> String {
    let mut output = String::with_capacity(if color { text.len() + 10 } else { text.len() });
    write_painted(&mut output, ink, text, color);
    output
}

/// Writes `text` with SGR codes for `ink` into `output`.
pub(super) fn write_painted(output: &mut String, ink: Ink, text: &str, color: bool) {
    write_styled(output, ink, color, |output| output.push_str(text));
}

/// Writes arbitrary content surrounded by the SGR pair for `ink`.
pub(super) fn write_styled(
    output: &mut String,
    ink: Ink,
    color: bool,
    write: impl FnOnce(&mut String),
) {
    if !color {
        write(output);
        return;
    }
    let (open, close) = sgr(ink);
    output.push_str(open);
    write(output);
    output.push_str(close);
}

/// Inclusive ranges of the East Asian Wide and Fullwidth code points.
///
/// This is deliberately not the `East_Asian_Width` table: `U+3248..=U+324F`
/// and `U+A4C7..=U+A95F` are wide there but not here, and every Ambiguous
/// code point - including `U+2329`/`U+232A` - is one column here.
const WIDE_RANGES: &[(u32, u32)] = &[
    (0x1100, 0x115F),   // Hangul Jamo
    (0x2329, 0x232A),   // Left- and right-pointing angle brackets
    (0x2E80, 0x303E),   // CJK Radicals Supplement .. CJK Symbols and Punctuation
    (0x3040, 0x3247),   // Hiragana .. Enclosed CJK Letters and Months
    (0x3250, 0x4DBF),   // Enclosed CJK Letters and Months .. CJK Unified Ideographs Extension A
    (0x4E00, 0xA4C6),   // CJK Unified Ideographs .. Yi Radicals
    (0xA960, 0xA97C),   // Hangul Jamo Extended-A
    (0xAC00, 0xD7A3),   // Hangul Syllables
    (0xF900, 0xFAFF),   // CJK Compatibility Ideographs
    (0xFE10, 0xFE19),   // Vertical Forms
    (0xFE30, 0xFE6B),   // CJK Compatibility Forms .. Small Form Variants
    (0xFF01, 0xFF60),   // Fullwidth Forms
    (0xFFE0, 0xFFE6),   // Fullwidth Signs
    (0x1B000, 0x1B001), // Kana Supplement
    (0x1F200, 0x1F251), // Enclosed Ideographic Supplement
    (0x20000, 0x3FFFD), // CJK Unified Ideographs Extension B .. Tertiary Ideographic Plane
];

/// Terminal columns of `text`.
///
/// The fast paths matter for long reports:
///
/// 1. Printable ASCII is counted by byte length, with controls such as tab
///    and DEL disqualified so they take no column.
/// 2. VT control sequences are stripped, then the fast path is retried: an
///    all-escape string can become printable ASCII.
/// 3. A single remaining code point is one grapheme cluster and skips
///    segmentation; other text is segmented into clusters.
#[must_use]
pub(super) fn text_width(text: &str) -> usize {
    if is_printable_ascii(text) {
        return text.len();
    }
    let visible = strip_terminal_sequences(text);
    if is_printable_ascii(&visible) {
        return visible.len();
    }
    let mut code_points = visible.chars();
    if matches!((code_points.next(), code_points.next()), (Some(_), None)) {
        return grapheme_width(&visible);
    }
    visible.graphemes(true).map(grapheme_width).sum()
}

/// Terminal columns of one grapheme cluster.
///
/// Emoji presentation is checked before the wide ranges, so an emoji
/// presentation wins over a narrow base: `☺️` is two columns although
/// `U+263A` is not wide.
fn grapheme_width(grapheme: &str) -> usize {
    // The base is the first code point that is ignored by neither the
    // terminal nor the renderer. A cluster of only ignorables takes no
    // column.
    let Some(base) = grapheme
        .chars()
        .find(|&character| !is_non_printable_character(character))
    else {
        return 0;
    };
    if is_emoji_grapheme(grapheme) {
        return 2;
    }
    if is_wide_character(base) { 2 } else { 1 }
}

/// Inclusive ranges of the `Default_Ignorable_Code_Point` property.
///
/// The property is not redundant with the general categories below:
/// `U+200B` is a space separator, `U+115F`/`U+3164`/`U+FFA0` are letters,
/// and `U+2065`, `U+FFF0..=U+FFF8` and the unassigned tail of the tags
/// block are unassigned, so the categories alone would give each of them a
/// column.
const DEFAULT_IGNORABLE_RANGES: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),   // SOFT HYPHEN
    (0x034F, 0x034F),   // COMBINING GRAPHEME JOINER
    (0x061C, 0x061C),   // ARABIC LETTER MARK
    (0x115F, 0x1160),   // HANGUL CHOSEONG FILLER .. HANGUL JUNGSEONG FILLER
    (0x17B4, 0x17B5),   // KHMER VOWEL INHERENT AQ .. KHMER VOWEL INHERENT AA
    (0x180B, 0x180F),   // MONGOLIAN FREE VARIATION SELECTORS and VOWEL SEPARATOR
    (0x200B, 0x200F),   // ZERO WIDTH SPACE .. RIGHT-TO-LEFT MARK
    (0x202A, 0x202E),   // LEFT-TO-RIGHT EMBEDDING .. RIGHT-TO-LEFT OVERRIDE
    (0x2060, 0x206F),   // WORD JOINER .. NOMINAL DIGIT SHAPES
    (0x3164, 0x3164),   // HANGUL FILLER
    (0xFE00, 0xFE0F),   // VARIATION SELECTOR-1 .. 16
    (0xFEFF, 0xFEFF),   // ZERO WIDTH NO-BREAK SPACE
    (0xFFA0, 0xFFA0),   // HALFWIDTH HANGUL FILLER
    (0xFFF0, 0xFFF8),   // <reserved>
    (0x1BCA0, 0x1BCA3), // SHORTHAND FORMAT LETTER OVERLAP .. SHORTHAND FORMAT UP STEP
    (0x1D173, 0x1D17A), // MUSICAL SYMBOL BEGIN BEAM .. MUSICAL SYMBOL END PHRASE
    // LANGUAGE TAG, TAG SPACE .. CANCEL TAG, VARIATION SELECTOR-17 .. 256 and
    // the unassigned ranges between them, merged into the one span they form.
    (0xE0000, 0xE0FFF),
];

/// Whether a code point carries the `Default_Ignorable_Code_Point` property.
fn is_default_ignorable(character: char) -> bool {
    let code_point = character as u32;
    DEFAULT_IGNORABLE_RANGES
        .iter()
        .any(|&(start, end)| (start..=end).contains(&code_point))
}

/// Whether a code point takes no column of its own.
///
/// Surrogates cannot occur in a Rust `char`, so the four general categories
/// plus default-ignorable cover every non-printable code point.
fn is_non_printable_character(character: char) -> bool {
    is_default_ignorable(character)
        || matches!(
            CodePointMapData::<GeneralCategory>::new().get(character),
            GeneralCategory::Control
                | GeneralCategory::Format
                | GeneralCategory::NonspacingMark
                | GeneralCategory::EnclosingMark
        )
}

/// The Unicode `Emoji_Presentation` property, backed by ICU compiled data.
fn is_emoji_presentation(character: char) -> bool {
    icu_properties::CodePointSetData::new::<icu_properties::props::EmojiPresentation>()
        .contains(character)
}

/// The Unicode `Extended_Pictographic` property. See [`is_emoji_presentation`].
fn is_extended_pictographic(character: char) -> bool {
    icu_properties::CodePointSetData::new::<icu_properties::props::ExtendedPictographic>()
        .contains(character)
}

/// Whether a grapheme cluster renders as an emoji.
///
/// A default emoji presentation anywhere in the cluster, a
/// text-presentation pictograph followed by VS16, or any keycap sequence is
/// two columns wide.
fn is_emoji_grapheme(grapheme: &str) -> bool {
    let mut characters = grapheme.chars().peekable();
    while let Some(character) = characters.next() {
        if is_emoji_presentation(character) || character == '\u{20E3}' {
            return true;
        }
        if is_extended_pictographic(character) && characters.peek() == Some(&'\u{FE0F}') {
            return true;
        }
    }
    false
}

fn is_wide_character(character: char) -> bool {
    let code_point = character as u32;
    WIDE_RANGES
        .iter()
        .any(|&(start, end)| (start..=end).contains(&code_point))
}

/// Whether every code point of `text` is printable ASCII: no control
/// character (including tab and DEL) and no non-ASCII byte.
fn is_printable_ascii(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_graphic() || byte == b' ')
}

/// Characters after which a word wider than the available width may break.
///
/// There is no space: `wrap_text` splits on spaces first, and a space can
/// never appear inside the word `break_word` is given.
const BREAK_CHARACTERS: [char; 7] = ['\\', '/', '_', '.', ',', ';', '-'];

/// Whether a grapheme cluster is exactly one break character rather than
/// merely starting with one.
fn is_break_character(grapheme: &str) -> bool {
    let mut chars = grapheme.chars();
    match (chars.next(), chars.next()) {
        (Some(character), None) => BREAK_CHARACTERS.contains(&character),
        _ => false,
    }
}

/// Splits `word` into a head that fits `width` and the rest.
///
/// The head is cut at the last break character seen so far when there is
/// one, otherwise at the last cluster that still fit. At least one cluster
/// is always taken, so a cluster wider than `width` returns a head wider
/// than `width` rather than looping forever.
fn break_word(word: &str, width: usize) -> (&str, &str) {
    let mut head_end = 0;
    let mut head_width = 0;
    let mut break_end = 0;
    for (offset, grapheme) in word.grapheme_indices(true) {
        let cluster_width = text_width(grapheme);
        if head_end > 0 && head_width + cluster_width > width {
            break;
        }
        head_end = offset + grapheme.len();
        head_width += cluster_width;
        // Avoid a line of only the break character.
        if is_break_character(grapheme) && head_end > grapheme.len() {
            break_end = head_end;
        }
    }
    let cut = if break_end > 0 { break_end } else { head_end };
    (&word[..cut], &word[cut..])
}

/// Greedy word wrap to `width` terminal columns, streaming each line and its
/// display width to `emit` without building an intermediate `Vec`.
///
/// Consumed spaces are dropped; inner runs of spaces survive because
/// splitting on `' '` yields empty words that rejoin as `"  "`. A word
/// wider than `width` is hard-broken by [`break_word`].
pub(super) fn for_each_wrapped_line(
    text: &str,
    width: usize,
    full_width: usize,
    line: &mut String,
    mut emit: impl FnMut(usize, &str, usize),
) {
    if full_width <= width {
        emit(0, text, full_width);
        return;
    }
    let mut index = 0usize;
    line.clear();
    line.reserve(text.len());
    for word in text.split(' ') {
        let start_len = line.len();
        let had_line = start_len > 0;
        if had_line {
            line.push(' ');
        }
        line.push_str(word);
        if text_width(line) <= width {
            continue;
        }
        if had_line {
            line.truncate(start_len);
            let trimmed = trim_report_end(line);
            emit(index, trimmed, text_width(trimmed));
            index += 1;
            line.clear();
            line.push_str(word);
        }
        while text_width(line) > width {
            let (head, _) = break_word(line, width);
            let head_len = head.len();
            emit(index, head, text_width(head));
            index += 1;
            line.drain(..head_len);
        }
    }
    if !line.is_empty() {
        let trimmed = trim_report_end(line);
        emit(index, trimmed, text_width(trimmed));
    }
}

/// Greedy word wrap to `width` terminal columns, collecting each line.
#[cfg(test)]
#[must_use]
pub(super) fn wrap_text(text: &str, width: usize) -> Vec<Cow<'_, str>> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let full_width = text_width(text);
    for_each_wrapped_line(text, width, full_width, &mut line, |_, text_line, _| {
        lines.push(Cow::Owned(text_line.to_owned()));
    });
    lines
}

/// Wraps `text` in an OSC 8 hyperlink when `enabled`.
///
/// The URL is inserted verbatim: no percent-encoding and no `file://`
/// construction here, because callers build the URL themselves.
#[cfg(test)]
#[must_use]
pub(super) fn hyperlink<'a>(url: &str, text: &'a str, enabled: bool) -> Cow<'a, str> {
    if !enabled {
        return Cow::Borrowed(text);
    }
    Cow::Owned(format!("\u{1b}]8;;{url}\u{7}{text}\u{1b}]8;;\u{7}"))
}

/// Whether a hyperlink emits an OSC 8 sequence instead of the plain text.
///
/// Non-terminals and CI never support hyperlinks. On Windows support
/// requires Windows Terminal; elsewhere only a `dumb` terminal is refused.
/// An unset `TERM` counts as support.
fn hyperlink_supported(stdout_is_tty: bool) -> bool {
    hyperlink_supported_with(stdout_is_tty, cfg!(windows), &process_env)
}

/// [`hyperlink_supported`] with injected platform and environment.
pub(super) fn hyperlink_supported_with(
    stdout_is_tty: bool,
    is_windows: bool,
    get: &dyn Fn(&str) -> Option<String>,
) -> bool {
    if !stdout_is_tty || get("CI").is_some() {
        return false;
    }
    if is_windows {
        return get("WT_SESSION").is_some();
    }
    get("TERM").as_deref() != Some("dumb")
}

/// Whether the terminal can draw the Unicode symbols.
///
/// Outside Windows the answer is one negative probe: the Linux kernel
/// console cannot draw them, and every other terminal - including one with
/// `TERM` unset - is assumed to.
///
/// Windows checks nine probes in order. The first two require a non-empty
/// value; the others compare exact values, and the last is a prefix test.
fn unicode_supported() -> bool {
    unicode_supported_with(cfg!(windows), &process_env)
}

/// [`unicode_supported`] with injected platform and environment.
pub(super) fn unicode_supported_with(
    is_windows: bool,
    get: &dyn Fn(&str) -> Option<String>,
) -> bool {
    let eq = |key: &str, expected: &str| get(key).as_deref() == Some(expected);
    let nonempty = |key: &str| get(key).is_some_and(|value| !value.is_empty());

    if !is_windows {
        // Linux console (kernel).
        return !eq("TERM", "linux");
    }
    nonempty("WT_SESSION") // Windows Terminal
        || nonempty("TERMINUS_SUBLIME") // Terminus (<0.2.27)
        || eq("ConEmuTask", "{cmd::Cmder}") // ConEmu and cmder
        || eq("TERM_PROGRAM", "Terminus-Sublime")
        || eq("TERM_PROGRAM", "vscode")
        || eq("TERM", "xterm-256color")
        || eq("TERM", "alacritty")
        || eq("TERMINAL_EMULATOR", "JetBrains-JediTerm")
        || get("TERM").is_some_and(|term| term.starts_with("rxvt-unicode")) // fork of rxvt
}
#[cfg(test)]
mod tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn text_width_counts_terminal_columns() {
        for (text, expected) in [
            ("", 0),
            ("foo", 3),
            ("a\tb", 2),              // a tab is a control character: no column
            ("\u{007F}", 0),          // DEL is a control character too
            ("\u{2329}", 2),          // WIDE_RANGES, where `unicode-width` says 1
            ("简体中文", 8),          // CJK Unified Ideographs
            ("ひらがな", 8),          // Hiragana
            ("한국어", 6),            // Hangul Syllables
            ("\u{1F600}", 2),         // Emoji_Presentation
            ("\u{263A}\u{FE0F}", 2),  // Extended_Pictographic + VS16
            ("1\u{FE0F}\u{20E3}", 2), // keycap
            ("e\u{0301}", 1),         // base plus a nonspacing mark
            ("\u{200B}", 0),          // zero-width space is Default_Ignorable
            // One grapheme cluster, one base, one answer: summing per code
            // point would give 6.
            ("👨‍👩‍👧", 2),
            // Regional indicators are `Emoji_Presentation`, so a flag pair
            // is one two-column cluster.
            ("🇺🇸", 2),
        ] {
            assert_eq!(text_width(text), expected, "width of `{text}`");
        }
    }

    #[test]
    fn text_width_strips_vt_control_sequences() {
        assert_eq!(text_width("\u{1B}[31mfoo\u{1B}[0m"), 3, "SGR is invisible");
        assert_eq!(
            text_width("\u{1B}]8;;https://example.com\u{0007}link"),
            4,
            "an OSC hyperlink contributes only its text"
        );
        assert_eq!(text_width("\u{001B}"), 0, "a lone escape takes no column");
    }

    #[test]
    fn strip_terminal_sequences_removes_whole_sequences() {
        assert_eq!(strip_terminal_sequences("\u{1B}[1;31mx\u{1B}[0m"), "x");
        assert_eq!(strip_terminal_sequences("plain"), "plain");
    }

    #[test]
    fn default_ignorable_covers_the_code_points_general_category_misses() {
        // `Lo` (`115F`, `3164`, `FFA0`), `Zs` (`200B`) and `Cn` (`2065`,
        // `FFF0`, `E0000`) are outside `Control | Format | NonspacingMark |
        // EnclosingMark`, so only the property table keeps them at zero
        // columns the way `\p{Default_Ignorable_Code_Point}` does.
        for character in [
            '\u{115F}',
            '\u{200B}',
            '\u{2065}',
            '\u{3164}',
            '\u{FFA0}',
            '\u{FFF0}',
            '\u{E0000}',
        ] {
            assert!(
                is_non_printable_character(character),
                "U+{:04X} is default-ignorable",
                character as u32
            );
        }
        // A letter and two space separators outside the table take a column.
        for character in ['a', ' ', '\u{3000}'] {
            assert!(
                !is_non_printable_character(character),
                "U+{:04X} is printable",
                character as u32
            );
        }
    }

    #[test]
    fn paint_emits_sgr_codes() {
        assert_eq!(paint(Ink::Red, "x", true), "\u{1b}[31mx\u{1b}[39m");
        assert_eq!(paint(Ink::Yellow, "x", true), "\u{1b}[33mx\u{1b}[39m");
        assert_eq!(paint(Ink::Green, "x", true), "\u{1b}[32mx\u{1b}[39m");
        assert_eq!(paint(Ink::Blue, "x", true), "\u{1b}[34mx\u{1b}[39m");
        assert_eq!(paint(Ink::Dim, "x", true), "\u{1b}[2mx\u{1b}[22m");
        assert_eq!(paint(Ink::Underline, "x", true), "\u{1b}[4mx\u{1b}[24m");
    }

    #[test]
    fn paint_is_transparent_without_colour() {
        assert_eq!(
            paint(Ink::Red, "x", false),
            "x",
            "disabled colour must emit no escape at all"
        );
    }

    #[test]
    fn use_color_honours_an_explicit_choice() {
        assert!(
            !use_color(ColorChoice::Never, true),
            "an explicit off choice disables styling"
        );
        assert!(
            use_color(ColorChoice::Always, false),
            "an explicit on choice forces styling"
        );
    }

    #[test]
    fn color_support_follows_environment_probes() {
        // FORCE_COLOR wins over everything else.
        for value in ["", "1", "true", "2", "3"] {
            assert!(supports_color_depth(
                false,
                &env_of(&[("FORCE_COLOR", value)])
            ));
        }
        for value in ["0", "false", "4"] {
            assert!(
                !supports_color_depth(false, &env_of(&[("FORCE_COLOR", value), ("TERM", "xterm")])),
                "FORCE_COLOR={value} turns colour off even for a capable TERM",
            );
        }
        // The 2-colour switches.
        assert!(!supports_color_depth(
            false,
            &env_of(&[("NO_COLOR", "1"), ("TERM", "xterm-256color"),])
        ));
        assert!(
            supports_color_depth(false, &env_of(&[("NO_COLOR", ""), ("TERM", "xterm")])),
            "an empty NO_COLOR is ignored",
        );
        assert!(!supports_color_depth(false, &env_of(&[("TERM", "dumb")])));
        // CI: presence of a provider, not its value; the CI key itself is
        // also checked for presence.
        assert!(!supports_color_depth(false, &env_of(&[("CI", "1")])));
        assert!(!supports_color_depth(false, &env_of(&[("CI", "")])));
        assert!(supports_color_depth(
            false,
            &env_of(&[("CI", ""), ("GITHUB_ACTIONS", "")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("CI", ""), ("GITEA_ACTIONS", "")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("TF_BUILD", ""), ("AGENT_NAME", "")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("TERM", "xterm-truecolor")])
        ));
        assert!(supports_color_depth(false, &env_of(&[("TERM", "direct")])));
        // Terminal identification.
        assert!(supports_color_depth(
            false,
            &env_of(&[("COLORTERM", "truecolor")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("TERM", "xterm-256color")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("TERM_PROGRAM", "Apple_Terminal")])
        ));
        assert!(!supports_color_depth(false, &env_of(&[])));
    }

    #[test]
    fn wrap_text_returns_a_fitting_line() {
        assert_eq!(wrap_text("foo bar", 7), ["foo bar"]);
        assert_eq!(wrap_text("", 1), [""]);
    }

    #[test]
    fn wrap_text_breaks_at_spaces_and_drops_them() {
        assert_eq!(wrap_text("foo bar baz", 7), ["foo bar", "baz"]);
        assert_eq!(wrap_text("foo bar baz", 6), ["foo", "bar", "baz"]);
        assert_eq!(wrap_text("foo  bar", 5), ["foo", "bar"]);
    }

    #[test]
    fn wrap_text_keeps_inner_whitespace() {
        assert_eq!(wrap_text("foo  bar baz", 8), ["foo  bar", "baz"]);
    }

    #[test]
    fn wrap_text_breaks_long_words() {
        assert_eq!(wrap_text("aaaaaaaaaa", 4), ["aaaa", "aaaa", "aa"]);
        assert_eq!(
            wrap_text("foo aaaaaaaaaa", 4),
            ["foo", "aaaa", "aaaa", "aa"]
        );
    }

    #[test]
    fn wrap_text_prefers_break_characters() {
        assert_eq!(
            wrap_text("a/very/long/path", 7),
            ["a/very/", "long/", "path"]
        );
        assert_eq!(wrap_text("/long/path", 4), ["/lon", "g/", "path"]);
        assert_eq!(
            wrap_text("selector-max-specificity", 10),
            ["selector-", "max-", "specificit", "y"]
        );
    }

    #[test]
    fn wrap_text_breaks_by_terminal_columns() {
        assert_eq!(wrap_text("简体中文简体中文", 8), ["简体中文", "简体中文"]);
        assert_eq!(
            wrap_text("简体中文简体中文", 7),
            ["简体中", "文简体", "中文"]
        );
        assert_eq!(wrap_text("简体中文 简体中文", 8), ["简体中文", "简体中文"]);
    }

    #[test]
    fn wrap_text_takes_one_grapheme_per_line_at_least() {
        assert_eq!(wrap_text("简体", 1), ["简", "体"]);
    }

    #[test]
    fn wrap_text_breaks_a_word_wider_than_the_column() {
        // `breakWord` always takes at least one cluster, so a cluster wider
        // than the column still ends up on a line of its own rather than
        // looping forever.
        assert_eq!(wrap_text("简", 1), ["简"]);
    }

    #[test]
    fn color_support_on_windows_skips_terminal_probes() {
        assert!(supports_color_depth(true, &env_of(&[])));
        assert!(
            supports_color_depth(true, &env_of(&[("TERM", "linux")])),
            "non-empty TERM is ignored on Windows"
        );
        assert!(
            !supports_color_depth(true, &env_of(&[("TERM", "dumb")])),
            "a dumb TERM still disables colour before the platform check"
        );
        assert!(!supports_color_depth(true, &env_of(&[("NO_COLOR", "1")])));
    }

    #[test]
    fn platform_probes_for_hyperlinks_and_unicode_are_injected() {
        assert!(!unicode_supported_with(
            false,
            &env_of(&[("TERM", "linux")])
        ));
        assert!(unicode_supported_with(false, &env_of(&[("TERM", "xterm")])));
        assert!(unicode_supported_with(false, &env_of(&[])));
        assert!(unicode_supported_with(
            true,
            &env_of(&[("WT_SESSION", "1")])
        ));
        assert!(!unicode_supported_with(
            true,
            &env_of(&[("WT_SESSION", "")])
        ));
        assert!(unicode_supported_with(
            true,
            &env_of(&[("TERM", "rxvt-unicode-256color")])
        ));
        assert!(!unicode_supported_with(true, &env_of(&[("TERM", "linux")])));

        assert!(!hyperlink_supported_with(false, false, &env_of(&[])));
        assert!(!hyperlink_supported_with(
            true,
            false,
            &env_of(&[("CI", "")])
        ));
        assert!(hyperlink_supported_with(
            true,
            false,
            &env_of(&[("TERM", "xterm")])
        ));
        assert!(!hyperlink_supported_with(
            true,
            false,
            &env_of(&[("TERM", "dumb")])
        ));
        assert!(hyperlink_supported_with(
            true,
            true,
            &env_of(&[("WT_SESSION", "")])
        ));
        assert!(!hyperlink_supported_with(true, true, &env_of(&[])));
    }

    #[test]
    fn hyperlink_emits_osc8_with_bel() {
        assert_eq!(
            hyperlink("file:///a", "a", true),
            "\u{1b}]8;;file:///a\u{7}a\u{1b}]8;;\u{7}",
        );
        assert_eq!(hyperlink("file:///a", "a", false), "a");
    }
    #[test]
    fn teamcity_and_terminal_family_probes_match_the_decision_tables() {
        for (version, expected) in [
            ("9.1.0", true),
            ("9.0.0", false),
            ("9.1", false),
            ("10.0", true),
            ("10", false),
            ("9.01.0", true),
            ("91.0", true),
        ] {
            assert_eq!(
                is_teamcity_version(version),
                expected,
                "TEAMCITY_VERSION={version}"
            );
        }
        for (term, expected) in [
            ("screen", true),
            ("vt100", true),
            ("vt220", true),
            ("con80x25", true),
            ("conx25", true),
            ("con80x", false),
            ("con", false),
            ("xterm-kitty", true),
            ("rxvt-unicode-24bit", true),
            ("unknown", false),
        ] {
            assert_eq!(
                term_supports_color(term),
                expected,
                "lower-cased TERM={term}"
            );
        }
        assert!(supports_color_depth(
            false,
            &env_of(&[("TEAMCITY_VERSION", "9.1.0")])
        ));
        assert!(!supports_color_depth(
            false,
            &env_of(&[("TEAMCITY_VERSION", "9.0.0")])
        ));
        assert!(supports_color_depth(
            false,
            &env_of(&[("FORCE_COLOR", "1"), ("TERM", "dumb")])
        ));
    }

    #[test]
    fn color_support_handles_ci_tmux_and_two_colour_switches() {
        for provider in CI_PROVIDERS.iter().copied() {
            assert!(
                supports_color_depth(false, &env_of(&[("CI", ""), (provider, "")])),
                "CI provider {provider}"
            );
        }
        assert!(
            !supports_color_depth(false, &env_of(&[("GITHUB_ACTIONS", "")])),
            "a provider without CI does not enable colour"
        );
        assert!(supports_color_depth(
            false,
            &env_of(&[("CI", ""), ("CI_NAME", "codeship")])
        ));
        assert!(!supports_color_depth(
            false,
            &env_of(&[("CI", ""), ("CI_NAME", "other")])
        ));
        assert!(supports_color_depth(false, &env_of(&[("TMUX", "1")])));
        assert!(
            !supports_color_depth(false, &env_of(&[("TMUX", "")])),
            "an empty TMUX is ignored"
        );
        assert!(supports_color_depth(
            false,
            &env_of(&[("TF_BUILD", ""), ("AGENT_NAME", "")])
        ));
        assert!(!supports_color_depth(false, &env_of(&[("TF_BUILD", "")])));
        assert!(!supports_color_depth(
            false,
            &env_of(&[("NODE_DISABLE_COLORS", "1")])
        ));
        for term in ["screen", "vt100", "vt220", "con80x25", "eterm"] {
            assert!(
                supports_color_depth(false, &env_of(&[("TERM", term)])),
                "TERM={term}"
            );
        }
        assert!(!supports_color_depth(
            false,
            &env_of(&[("TERM", "unknown"), ("COLORTERM", "")])
        ));
    }

    #[test]
    fn auto_color_uses_force_color_and_tty_state() {
        assert!(!use_color_with(
            ColorChoice::Auto,
            false,
            false,
            &env_of(&[])
        ));
        assert!(use_color_with(
            ColorChoice::Auto,
            false,
            false,
            &env_of(&[("FORCE_COLOR", "1")])
        ));
        assert!(use_color_with(ColorChoice::Auto, true, true, &env_of(&[])));
        assert!(!use_color_with(
            ColorChoice::Auto,
            true,
            false,
            &env_of(&[])
        ));
    }
}
