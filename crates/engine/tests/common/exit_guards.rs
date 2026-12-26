//! The helpers of the guard tests of the exit tests (`m16_exit.rs`,
//! `m17_exit.rs`, `m18_exit.rs`): each map of tests and files is checked
//! against the sources. `swb-automation` includes this file with `#[path]`
//! (`crates/automation/tests/common/mod.rs`); it needs `crate::common::repo_root`.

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
    let assigned: std::collections::BTreeSet<&str> =
        lists.iter().flat_map(|(_, l)| l.iter().copied()).collect();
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

/// The names of the functions of a Python file of hostile cases that start with `prefix`
/// (sorted), with the number of `@case(` decorators.
pub(crate) fn hostile_functions(path: &str, prefix: &str) -> (Vec<String>, usize) {
    let source = read(path);
    let mut names: Vec<String> = source
        .lines()
        .filter_map(|l| l.strip_prefix("def "))
        .filter_map(|l| l.split('(').next())
        .filter(|n| n.starts_with(prefix))
        .map(str::to_owned)
        .collect();
    names.sort_unstable();
    (names, source.matches("\n@case(").count())
}

/// The defined test `name` of `file`, as a problem text if it is not.
pub(crate) fn test_problem(
    item: &str,
    file: &str,
    name: &str,
    ignored: bool,
    out: &mut Vec<String>,
) {
    match std::fs::read_to_string(repo_root().join(file)) {
        Ok(source) if defines(file, &source, name, ignored) => {}
        Ok(_) => out.push(format!("{item}: {file} has no test or case {name}")),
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

/// The check of the hostile cases of the Python files `files` (file, name prefix, count):
/// every case has a decorator, the count is right and the cases are exactly the named ones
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
