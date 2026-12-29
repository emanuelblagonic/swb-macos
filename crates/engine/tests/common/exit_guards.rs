//! The helpers of the guard tests of the exit tests (`m16_exit.rs`,
//! `m17_exit.rs`, `m18_exit.rs`): each map of tests and files is checked
//! against the sources. `swb-automation` includes this file with `#[path]`
//! (`crates/automation/tests/common/mod.rs`); it needs `crate::common::repo_root`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::common::repo_root;

/// The text of the file `path` (relative to the repository root).
pub(crate) fn read(path: &str) -> String {
    std::fs::read_to_string(repo_root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Whether `source` defines the function `name` (Rust `fn NAME(` or Python `def NAME(`),
/// after its indent and the qualifiers `pub`, `pub(crate)`, `pub(super)`, `async`, `const`
/// and `unsafe`; the name in a comment or a string does not count. For a Rust function,
/// `ignored` says whether the attributes and comments right above it must have `#[ignore]`
/// (the ignored test) or not (a test that runs); both need `#[test]`. A test that lost its
/// attribute would leave its map pointing at nothing that runs.
pub(crate) fn defines(file: &str, source: &str, name: &str, ignored: bool) -> bool {
    let python = std::path::Path::new(file)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("py"));
    let lines: Vec<&str> = source.lines().collect();
    lines.iter().enumerate().any(|(i, line)| {
        heads(line, name, python) && (python || runs_as_test(&lines[..i], ignored))
    })
}

/// Whether the attributes and comments at the end of `above` mark a function as `#[test]`
/// with (`ignored`) or without `#[ignore]`.
fn runs_as_test(above: &[&str], ignored: bool) -> bool {
    let marks: Vec<&str> = above
        .iter()
        .rev()
        .map(|l| l.trim())
        .take_while(|l| l.starts_with("#[") || l.starts_with("//"))
        .collect();
    marks.iter().any(|l| l.starts_with("#[test]"))
        && marks.iter().any(|l| l.starts_with("#[ignore")) == ignored
}

/// Whether `line` starts the definition of `name` (`fn NAME(`, or `def NAME(` in Python).
fn heads(line: &str, name: &str, python: bool) -> bool {
    const QUALIFIERS: [&str; 6] = [
        "pub(crate) ",
        "pub(super) ",
        "pub ",
        "async ",
        "const ",
        "unsafe ",
    ];
    let head = if python {
        format!("def {name}(")
    } else {
        format!("fn {name}(")
    };
    let mut rest = line.trim_start();
    while let Some(stripped) = QUALIFIERS.iter().find_map(|q| rest.strip_prefix(q)) {
        rest = stripped;
    }
    rest.starts_with(&head)
}

/// The names of the cases of a probe file (`{"cases": [{"name": ...}]}`).
pub(crate) fn probe_cases(path: &str) -> Vec<String> {
    let parsed: Value = serde_json::from_str(&read(path)).expect("a probe file is JSON");
    parsed["cases"]
        .as_array()
        .expect("a probe file has a list of cases")
        .iter()
        .map(|c| c["name"].as_str().expect("a case has a name").to_owned())
        .collect()
}

/// Checks that every case of the probe file `probe` has an answer with rows in `answer_file` and
/// is in one of the `lists` (`(label, cases)`), that there is no answer or listed name that is
/// not a case, and that the case count is `count`. Returns the problems.
pub(crate) fn check_probe_cases(
    probe: &str,
    answer_file: &str,
    count: usize,
    lists: &[(&str, &[&str])],
) -> Vec<String> {
    let cases = probe_cases(probe);
    let answers: Value = serde_json::from_str(&read(answer_file)).expect("answers are JSON");
    let answers = answers["cases"].as_array().expect("answers have cases");
    let assigned: BTreeSet<&str> = lists.iter().flat_map(|(_, l)| l.iter().copied()).collect();
    let mut problems = Vec::new();
    if cases.len() != count {
        problems.push(format!(
            "{probe} has {} cases, the exit test expects {count}: update it",
            cases.len()
        ));
    }
    for name in &cases {
        match answers.iter().find(|a| a["name"] == name.as_str()) {
            None => problems.push(format!("{name} has no answer in {answer_file}")),
            Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                problems.push(format!("{name}: the answer has no rows"));
            }
            Some(_) => {}
        }
        if !assigned.contains(name.as_str()) {
            problems.push(format!("{name} belongs to none of the items"));
        }
    }
    for a in answers {
        let name = a["name"].as_str().unwrap_or_default();
        if !cases.iter().any(|c| c == name) {
            problems.push(format!("{answer_file}: {name} is not a case of {probe}"));
        }
    }
    for (label, list) in lists {
        for name in *list {
            if !cases.iter().any(|c| c == name) {
                problems.push(format!("{label} lists {name}, which is no probe case"));
            }
        }
    }
    problems
}

/// The names of the functions of a Python file of hostile cases (sorted), with the number of
/// `@case(` decorators. A `prefix` selects the functions whose name starts with it; the empty
/// prefix selects the function after each `@case(` line, which skips the helpers of the file
/// (`_png`, `storm_steps`).
pub(crate) fn hostile_functions(path: &str, prefix: &str) -> (Vec<String>, usize) {
    let source = read(path);
    let name_of = |def: &str| def.split('(').next().unwrap_or_default().to_owned();
    let mut names: Vec<String> = Vec::new();
    let mut decorators = 0;
    let mut pending = false;
    for line in source.lines() {
        if line.starts_with("@case(") {
            decorators += 1;
            pending = true;
        } else if let Some(def) = line.strip_prefix("def ") {
            let name = name_of(def);
            if prefix.is_empty() {
                if pending {
                    names.push(name);
                }
            } else if name.starts_with(prefix) {
                names.push(name);
            }
            pending = false;
        }
    }
    names.sort_unstable();
    (names, decorators)
}

/// The `family!` calls of a test file: (the test name, the probe constant, the prefixes) of
/// each. The probe tests of the automation crate make their tests with the macro
/// `family!(name, PROBE, check, "prefix", ...)`.
pub(crate) fn families(source: &str) -> Vec<(String, String, Vec<String>)> {
    let squashed: String = source.split_whitespace().collect();
    let mut out = Vec::new();
    for call in squashed.split("family!(").skip(1) {
        let body = call.split(");").next().unwrap_or_default();
        let args: Vec<&str> = body.split(',').collect();
        let [name, probe, _check, prefixes @ ..] = args.as_slice() else {
            continue;
        };
        let prefixes = prefixes
            .iter()
            .map(|p| p.trim_matches('"').to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        out.push(((*name).to_owned(), (*probe).to_owned(), prefixes));
    }
    out
}

/// The defined test `name` of `file`, as a problem text if it is not: a `#[test]` function, a
/// Python `def`, or a test that a macro of the probe tests makes (`family!(name, ...)`,
/// `every_case_has_chromium_values!`).
pub(crate) fn test_problem(
    item: &str,
    file: &str,
    name: &str,
    ignored: bool,
    out: &mut Vec<String>,
) {
    match std::fs::read_to_string(repo_root().join(file)) {
        Ok(source) => {
            let by_macro = families(&source).iter().any(|(n, ..)| n == name)
                || (name == "every_case_has_chromium_values"
                    && source.contains("every_case_has_chromium_values!("));
            if !defines(file, &source, name, ignored) && !by_macro {
                out.push(format!("{item}: {file} has no test or case {name}"));
            }
        }
        Err(e) => out.push(format!("{item}: {file}: {e}")),
    }
}

/// The number of entries of the table `name` (a `const NAME: ... = &[` up to its first
/// `];`) in the source `file`, as rustfmt writes it: a table of one tuple opens with
/// `= &[(`; in a longer table, each entry opens a line with four spaces and `(`.
pub(crate) fn table_entries(file: &str, name: &str) -> usize {
    let source = read(file);
    let start = source
        .find(&format!("const {name}:"))
        .unwrap_or_else(|| panic!("{file} has no table {name}"));
    let table = source[start..]
        .split("];")
        .next()
        .expect("a table ends with `];`");
    let mut lines = table.lines();
    if lines.next().is_some_and(|l| l.ends_with("= &[(")) {
        return 1;
    }
    lines.filter(|l| l.starts_with("    (")).count()
}

/// The number of lines of the table `name` in the source `file` (a `const NAME: ...` up to its
/// first `\n];`) that contain `head`, for a table of structs (`"    Departure {"`).
pub(crate) fn table_rows(file: &str, name: &str, head: &str) -> usize {
    let source = read(file);
    let start = source
        .find(&format!("const {name}:"))
        .unwrap_or_else(|| panic!("{file} has no table {name}"));
    source[start..]
        .split("\n];")
        .next()
        .expect("a table ends with `];`")
        .matches(head)
        .count()
}

/// The check of the hostile cases of the Python files `files` (file, name prefix, count; an empty
/// prefix: the function after each `@case(`): every case has a decorator, the count is right and
/// the cases are exactly the named ones
/// (`named`: file and function). Returns the number of cases of all the files.
pub(crate) fn check_hostile_files(files: &[(&str, &str, usize)], named: &[&(&str, &str)]) -> usize {
    let mut total = 0;
    for (file, prefix, count) in files {
        let (cases, decorators) = hostile_functions(file, prefix);
        // A helper whose name starts with the prefix would have no decorator.
        assert_eq!(
            decorators,
            cases.len(),
            "{file}: a case has no decorator or a helper has one"
        );
        assert_eq!(cases.len(), *count, "{file}");
        let mut mine: Vec<String> = named
            .iter()
            .filter(|(f, _)| f == file)
            .map(|(_, n)| (*n).to_owned())
            .collect();
        mine.sort_unstable();
        mine.dedup();
        assert_eq!(cases, mine, "the cases of {file} and the maps differ");
        total += cases.len();
    }
    total
}

/// A test that a map names: the file and the function.
pub(crate) type Named = (&'static str, &'static str);

/// Where Chromium's answer of the cases of a part is.
#[derive(Clone, Copy)]
pub(crate) enum Answer {
    /// The answer file of the probe (`Probe::answers`); the covering test names its
    /// `data/...` path. A probe without an answer file (`""`) has the values in its test.
    Probe,
    /// `{"cases": [{"name": ..., "results": [rows]}]}` in this file (under `crates/`); the
    /// covering test names its `tests/data/...` path.
    Cases(&'static str),
    /// An object with the case names as keys and a non-empty value in this file; the covering
    /// test names the case in quotes.
    Object(&'static str),
    /// An object with the case names as keys and a non-empty value (an object or a list) in this
    /// file; the covering test names the file (its last component).
    Keyed(&'static str),
    /// A list with one non-empty row for each case of the probe, in the order of the probe file
    /// (the rows have no name); the covering test names the file (its last two components).
    List(&'static str),
    /// The answer is a row of the covering test's own table: the test names the case in quotes.
    InTest,
    /// No committed answer that a test reads; the reason.
    Tool(&'static str),
}

/// What runs the cases of a part.
#[derive(Clone, Copy)]
pub(crate) enum How {
    /// These tests (each file names the probe file and the answer file).
    Tests(&'static [Named]),
    /// These test files (each names the probe file, or the case in quotes where the answer needs
    /// it).
    Files(&'static [&'static str]),
    /// The `family!` calls of this test file on the probe constant of this name: every case of
    /// the part must start with a prefix of one of them.
    Family(&'static str, &'static str),
    /// No test; the reason, which starts with `backlog:` or `tool:`.
    Gap(&'static str),
}

/// The cases of a probe file that one answer and one cover serve: a name, a prefix that ends
/// with `-`, or `*` for all that no earlier part claims. The first part that fits claims a case.
pub(crate) struct Part {
    pub(crate) cases: &'static str,
    pub(crate) count: usize,
    pub(crate) answer: Answer,
    pub(crate) how: How,
}

/// A probe file that an item owns: Chromium's answer file (`""`: none, the test holds the
/// values), the number of its distinct cases and its parts.
pub(crate) struct Probe {
    pub(crate) file: &'static str,
    pub(crate) answers: &'static str,
    pub(crate) count: usize,
    pub(crate) parts: &'static [Part],
}

/// The parsed JSON files that the guards read, by path.
#[derive(Default)]
pub(crate) struct Files(BTreeMap<&'static str, Value>);

impl Files {
    /// The parsed file `file`.
    pub(crate) fn get(&mut self, file: &'static str) -> &Value {
        self.0.entry(file).or_insert_with(|| {
            // The probe tool writes `NaN` and `Infinity` for values that JSON lacks.
            let text = read(file)
                .replace("-Infinity", "null")
                .replace("Infinity", "null")
                .replace("NaN", "null");
            serde_json::from_str(&text).expect("answers are JSON")
        })
    }
}

/// Whether the part `cases` claims the case `name`.
pub(crate) fn claims(cases: &str, name: &str) -> bool {
    match cases {
        "*" => true,
        prefix if prefix.ends_with('-') => name.starts_with(prefix),
        exact => name == exact,
    }
}

/// Whether the case `name` has Chromium's answer of the kind `answer` in `answers` (the answer
/// file of its probe), as a problem text if it has not. Returns the answer file that it is in.
fn answer_problem(
    files: &mut Files,
    name: &str,
    answer: Answer,
    answers: &'static str,
) -> (Option<&'static str>, Option<String>) {
    let file = match answer {
        Answer::Probe if answers.is_empty() => return (None, None),
        Answer::Probe => answers,
        Answer::Cases(file) | Answer::Object(file) | Answer::Keyed(file) => file,
        Answer::InTest | Answer::List(_) => return (None, None),
        Answer::Tool(reason) => {
            assert_ne!(reason, "", "{name}");
            return (None, None);
        }
    };
    let problem = if let Answer::Object(_) = answer {
        match files.get(file)[name].as_object() {
            Some(values) if !values.is_empty() => None,
            _ => Some(format!("{name} has no values in {file}")),
        }
    } else if let Answer::Keyed(_) = answer {
        if is_empty(&files.get(file)[name]) {
            Some(format!("{name} has no values in {file}"))
        } else {
            None
        }
    } else {
        let found = files.get(file)["cases"]
            .as_array()
            .expect("answers have cases")
            .iter()
            .find(|a| a["name"] == name);
        match found {
            None => Some(format!("{name} has no answer in {file}")),
            Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                Some(format!("{name}: the answer in {file} has no rows"))
            }
            Some(_) => None,
        }
    };
    (Some(file), problem)
}

/// Whether a JSON value holds nothing: null, an empty string, list or object.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// The last `n` components of the path `file`.
fn tail(file: &str, n: usize) -> String {
    let parts: Vec<&str> = file.split('/').collect();
    parts[parts.len().saturating_sub(n)..].join("/")
}

/// The problems of the test file `test` as the cover of the case `name` by `part`: it must name
/// the probe file, and, as the answer of the part says, read the answer file or name the case.
fn source_problems(label: &str, probe: &Probe, name: &str, part: &Part, test: &str) -> Vec<String> {
    let mut out = Vec::new();
    let short = probe.file.trim_start_matches("tools/probes/");
    let source = read(test);
    if !source.contains(probe.file) && !source.contains(short) {
        out.push(format!("{label}: {test} does not name the file"));
    }
    let quoted = source.contains(&format!("\"{name}\""));
    match part.answer {
        Answer::Probe if !probe.answers.is_empty() => {
            let data = format!(
                "data/{}",
                probe.answers.rsplit('/').next().unwrap_or(probe.answers)
            );
            if !source.contains(&data) && !source.contains(probe.answers) {
                out.push(format!("{label}: {test} does not read {data}"));
            }
        }
        Answer::Cases(file) => {
            let data = file.trim_start_matches("crates/automation/");
            if !source.contains(data) {
                out.push(format!("{label}: {test} does not read {data}"));
            }
        }
        Answer::Keyed(file) if !source.contains(&tail(file, 1)) => {
            out.push(format!("{label}: {test} does not read {}", tail(file, 1)));
        }
        Answer::List(file) if !source.contains(&tail(file, 2)) => {
            out.push(format!("{label}: {test} does not read {}", tail(file, 2)));
        }
        Answer::Object(_) | Answer::InTest if !quoted => {
            out.push(format!("{label}: {test} does not name the case {name}"));
        }
        _ => {}
    }
    out
}

/// The problems of the cover of the case `name` by `part`: a test file that does not name the
/// probe file, the answer file or the case where it must, a `family!` that does not fit, and a
/// reason without a kind.
pub(crate) fn cover_problems(
    label: &str,
    probe: &Probe,
    name: &str,
    part: &Part,
    out: &mut Vec<String>,
) {
    match part.how {
        How::Gap(reason) => {
            if !reason.starts_with("backlog:") && !reason.starts_with("tool:") {
                out.push(format!("{label}: {name}: the reason has no kind: {reason}"));
            }
        }
        How::Tests(tests) => {
            assert!(!tests.is_empty(), "{name}");
            for (test, _) in tests {
                out.extend(source_problems(label, probe, name, part, test));
            }
        }
        How::Files(tests) => {
            assert!(!tests.is_empty(), "{name}");
            for test in tests {
                out.extend(source_problems(label, probe, name, part, test));
            }
        }
        How::Family(test, ident) => {
            let source = read(test);
            if !source.contains(probe.file) {
                out.push(format!("{label}: {test} does not name the file"));
            }
            if !probe.answers.is_empty() && !source.contains(probe.answers) {
                out.push(format!("{label}: {test} does not name {}", probe.answers));
            }
            let fits = families(&source)
                .iter()
                .any(|(_, p, prefixes)| p == ident && prefixes.iter().any(|x| name.starts_with(x)));
            if !fits {
                out.push(format!(
                    "{label}: {name} fits no prefix of a `family!` on {ident} in {test}"
                ));
            }
        }
    }
}

/// Checks one probe: the count, the claim of every case by one part, the counts of the parts,
/// the answers, the cover, and that each answer file holds exactly the cases that the parts give
/// it.
pub(crate) fn check_probe(
    label: &str,
    probe: &Probe,
    problems: &mut Vec<String>,
    files: &mut Files,
) {
    let mut names = probe_cases(probe.file);
    names.sort_unstable();
    names.dedup();
    let label = format!("{label} {}", probe.file);
    if names.len() != probe.count {
        problems.push(format!(
            "{label} has {} cases, the exit test expects {}: update it",
            names.len(),
            probe.count
        ));
    }
    let mut claimed: BTreeMap<&str, usize> = BTreeMap::new();
    let mut answered: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut listed: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &names {
        let Some(part) = probe.parts.iter().find(|p| claims(p.cases, name)) else {
            problems.push(format!("{label}: {name} belongs to no part"));
            continue;
        };
        *claimed.entry(part.cases).or_default() += 1;
        let (file, problem) = answer_problem(files, name, part.answer, probe.answers);
        problems.extend(problem.map(|p| format!("{label}: {p}")));
        if let Some(file) = file {
            answered.entry(file).or_default().insert(name);
        }
        if let Answer::List(file) = part.answer {
            *listed.entry(file).or_default() += 1;
        }
        cover_problems(&label, probe, name, part, problems);
    }
    for part in probe.parts {
        let got = claimed.get(part.cases).copied().unwrap_or(0);
        if got != part.count {
            problems.push(format!(
                "{label}: the part {} claims {got} cases, the map says {}",
                part.cases, part.count
            ));
        }
    }
    // A list holds one non-empty row for each case that the parts give it.
    for (file, count) in listed {
        let rows = files
            .get(file)
            .as_array()
            .expect("an answer list is a list");
        if rows.len() != count || rows.iter().any(is_empty) {
            problems.push(format!(
                "{label}: {file} has {} rows (or an empty one), the map gives it {count} cases",
                rows.len()
            ));
        }
    }
    // An answer file holds the cases that the parts give it, no other.
    for (file, mine) in answered {
        let value = files.get(file);
        let in_file: BTreeSet<String> = match value["cases"].as_array() {
            Some(list) => list
                .iter()
                .map(|a| a["name"].as_str().unwrap_or_default().to_owned())
                .collect(),
            None => value
                .as_object()
                .expect("an answer file is an object")
                .keys()
                .filter(|k| names.contains(k))
                .cloned()
                .collect(),
        };
        let mine: BTreeSet<String> = mine.iter().map(|n| (*n).to_owned()).collect();
        if in_file != mine {
            problems.push(format!(
                "{label}: {file} and the map differ: {:?}",
                in_file.symmetric_difference(&mine).collect::<Vec<_>>()
            ));
        }
    }
}

/// The items of `docs/roadmap.md` under "## Backlog" (a line that starts with `- ` opens one),
/// each with its white space collapsed to one space.
pub(crate) fn backlog_items() -> Vec<String> {
    let roadmap = read("docs/roadmap.md");
    let start = roadmap
        .find("\n## Backlog")
        .expect("the roadmap has a backlog");
    let mut items: Vec<String> = Vec::new();
    for line in roadmap[start..].lines() {
        if line.starts_with("- ") {
            items.push(String::new());
        }
        if let Some(item) = items.last_mut() {
            item.push(' ');
            item.push_str(line.trim());
        }
    }
    items
        .iter()
        .map(|i| i.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}
