use crate::ui::strings::strings;
use std::path::PathBuf;

/// `moa.exe [--config-dir DIR] [--dir DIR] [-- command args...]`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// `None` is `%APPDATA%\moa`.
    pub config_dir: Option<PathBuf>,
    /// Where the first tab starts.
    pub dir: Option<PathBuf>,
    /// The command line of the first tab.
    pub command: Option<String>,
}

impl Args {
    /// The error is a sentence for people.
    pub fn parse(args: impl IntoIterator<Item = String>, korean: bool) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let slot = match arg.as_str() {
                "--config-dir" => &mut parsed.config_dir,
                "--dir" => &mut parsed.dir,
                "--" => {
                    let words: Vec<String> = args.by_ref().map(|word| quoted(&word)).collect();
                    parsed.command = (!words.is_empty()).then(|| words.join(" "));
                    continue;
                }
                _ => return Err(strings(korean).unknown_argument.replace("{}", &arg)),
            };
            let value = args.next();
            *slot = Some(
                value
                    .ok_or_else(|| strings(korean).missing_value.replace("{}", &arg))?
                    .into(),
            );
        }
        Ok(parsed)
    }
}

/// Undoes how a program splits its command line, so the word arrives as it was.
fn quoted(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '\t', '"']) {
        return word.into();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in word.chars() {
        match c {
            '\\' => backslashes += 1,
            // Backslashes only count as escapes in front of a quote.
            '"' => {
                out.push_str(&"\\".repeat(backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(backslashes));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(|arg| arg.to_string()), false)
    }

    #[test]
    fn arguments() {
        assert_eq!(parse(&[]), Ok(Args::default()));
        let all = parse(&[
            "--dir",
            "C:\\a b",
            "--config-dir",
            "D:\\c",
            "--",
            "wsl",
            "--dir",
            "~",
        ]);
        let expected = Args {
            config_dir: Some("D:\\c".into()),
            dir: Some("C:\\a b".into()),
            command: Some("wsl --dir ~".into()),
        };
        assert_eq!(all, Ok(expected));
        assert!(parse(&["--dir"]).unwrap_err().contains("--dir"));
        assert!(parse(&["--wrong"]).unwrap_err().contains("--wrong"));
    }

    #[test]
    fn words_survive_the_command_line() {
        for (word, expected) in [
            ("plain", "plain"),
            ("", r#""""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(quoted(word), expected);
        }
    }
}
