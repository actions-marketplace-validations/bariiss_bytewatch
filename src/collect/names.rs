//! Maps an executable path to the name people know the app by.

/// Helpers inside a macOS bundle are reported as the outermost app, so every
/// "Google Chrome Helper" counts towards "Google Chrome".
pub fn from_path(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if let Some(app) = parts.iter().find_map(|p| p.strip_suffix(".app")).filter(|n| !n.is_empty()) {
        return Some(app.to_owned());
    }
    // Self-updating tools live in paths like "tool/versions/1.2.3": skip up to "tool".
    let name = parts.iter().rev().find(|p| !is_version(p) && **p != "versions")?;
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    let name = match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".exe") => &name[..at],
        _ => name,
    };
    (!name.is_empty()).then(|| name.to_owned())
}

fn is_version(part: &str) -> bool {
    let part = part.strip_prefix('v').unwrap_or(part);
    part.contains('.')
        && part.starts_with(|c: char| c.is_ascii_digit())
        && part.chars().all(|c| c.is_ascii_digit() || c == '.')
}

#[cfg(test)]
mod tests {
    use super::from_path;

    fn name(path: &str) -> String {
        from_path(path).unwrap()
    }

    #[test]
    fn groups_bundle_helpers_under_the_outer_app() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/X.framework/Helpers/\
                      Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper";
        assert_eq!(name(helper), "Google Chrome");
    }

    #[test]
    fn uses_the_file_name_elsewhere() {
        assert_eq!(name("/usr/bin/curl"), "curl");
        assert_eq!(name(r"C:\Program Files\Mozilla Firefox\firefox.exe"), "firefox");
        assert_eq!(name(r"C:\Windows\explorer.EXE"), "explorer");
        assert_eq!(name("/usr/lib/firefox/firefox (deleted)"), "firefox");
        assert_eq!(name("/opt/çığ/ığü"), "ığü");
    }

    #[test]
    fn skips_version_directories() {
        assert_eq!(name("/Users/me/.local/share/claude/versions/2.1.358"), "claude");
        assert_eq!(name("/usr/bin/python3.13"), "python3.13");
    }

    #[test]
    fn rejects_empty_paths() {
        assert_eq!(from_path(""), None);
    }
}
