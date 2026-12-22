//! The application bundle of macOS (`swb.app`, `tools/macos/bundle.sh`).
//!
//! The Finder starts an application without arguments, so the defaults of
//! the command line are the only settings there. The application is for
//! browsing, not for tests: JavaScript is on in it unless the command line
//! says otherwise.

use std::path::Path;

/// True if this process runs from the executable of an application bundle.
/// Always false on other systems.
pub(crate) fn runs_as_application() -> bool {
    cfg!(target_os = "macos")
        && std::env::current_exe()
            .and_then(|executable| executable.canonicalize())
            .is_ok_and(|executable| is_in_bundle(&executable))
}

/// True for `NAME.app/Contents/MacOS/EXECUTABLE`.
fn is_in_bundle(executable: &Path) -> bool {
    let mut parents = executable.ancestors().skip(1);
    parents.next().is_some_and(|p| p.ends_with("MacOS"))
        && parents.next().is_some_and(|p| p.ends_with("Contents"))
        && parents
            .next()
            .is_some_and(|p| p.extension().is_some_and(|e| e == "app"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_executable_of_a_bundle_is_an_application() {
        let is = |path: &str| is_in_bundle(Path::new(path));
        assert!(is("/Applications/swb.app/Contents/MacOS/swb"));
        assert!(is("/x y/other.app/Contents/MacOS/swb"));
        assert!(!is("/repo/target/release/swb"));
        assert!(!is("/x/swb/Contents/MacOS/swb"));
        assert!(!is("/MacOS/swb"));
        assert!(!is("swb"));
    }
}
