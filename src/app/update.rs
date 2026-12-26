//! New versions of moa, from its releases on GitHub. People download and run them themselves.

use std::{
    env, fmt, fs,
    path::Path,
    time::{Duration, SystemTime},
};
use windows::{
    Data::Json::JsonObject,
    Foundation::Uri,
    Web::Http::{
        Filters::{HttpBaseProtocolFilter, HttpCookieUsageBehavior},
        HttpClient,
    },
    core::{HSTRING, Result, h},
};

/// The number stays the same when the repository or its owner gets another name, and nobody else
/// can get it.
const LATEST: &HSTRING = h!("https://api.github.com/repositories/1511029042/releases/latest");
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Its age is the time since the last look, for all windows together.
const STAMP: &str = "update-check";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut numbers = text.split('.').map(|number| number.parse().ok());
        let version = Self([numbers.next()??, numbers.next()??, numbers.next()??]);
        // Refuses what is left over, and spellings like +1 and 01.
        (version.to_string() == text).then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    page: String,
    version: Version,
}

impl Release {
    /// Takes the address of its page, and nothing else that Windows could open.
    pub fn parse(page: &str) -> Option<Self> {
        let (repository, version) = page.split_once("/releases/tag/v")?;
        let (owner, name) = repository
            .strip_prefix("https://github.com/")?
            .split_once('/')?;
        let is_plain = |text: &str| {
            let plain = |char: char| char.is_ascii_alphanumeric() || "-_.".contains(char);
            !text.is_empty() && text.chars().all(plain)
        };
        let version = Version::parse(version)?;
        (is_plain(owner) && is_plain(name)).then(|| Self {
            page: page.into(),
            version,
        })
    }

    pub fn page(&self) -> &str {
        &self.page
    }

    pub fn version(&self) -> Version {
        self.version
    }
}

/// Whether the setup program put this moa here. It would not replace any other.
pub fn is_installed() -> bool {
    env::current_exe().is_ok_and(|program| program.with_file_name("unins000.exe").is_file())
}

/// True once a day, for the first window that asks.
pub fn is_due(config_dir: &Path) -> bool {
    let stamp = config_dir.join(STAMP);
    let age = fs::metadata(&stamp)
        .and_then(|data| data.modified())
        .ok()
        // A time in the future has no age. It comes from a clock that was wrong.
        .and_then(|time| time.elapsed().ok());
    if age.is_some_and(|age| age < DAY) {
        return false;
    }
    // Windows keeps the time of an empty file that is written again, so this sets it. Without the
    // stamp every window would ask GitHub every time.
    fs::create_dir_all(config_dir)
        .and_then(|()| fs::File::create(stamp))
        .and_then(|stamp| stamp.set_modified(SystemTime::now()))
        .is_ok()
}

/// The newest release, when it is newer than this moa. Takes some seconds.
pub fn newer() -> Option<Release> {
    newer_in(&latest().ok()?)
}

fn latest() -> Result<HSTRING> {
    let filter = HttpBaseProtocolFilter::new()?;
    // Only the request leaves, and no window asks for a password.
    filter.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies)?;
    filter.SetAllowUI(false)?;
    let client = HttpClient::Create(&filter)?;
    // GitHub refuses requests without a name.
    let names = client.DefaultRequestHeaders()?.UserAgent()?;
    names.ParseAdd(h!("moa"))?;
    client.GetStringAsync(&Uri::CreateUri(LATEST)?)?.join()
}

fn newer_in(json: &HSTRING) -> Option<Release> {
    let page = JsonObject::Parse(json).ok()?.GetNamedString(h!("html_url"));
    let latest = Release::parse(&page.ok()?.to_string_lossy())?;
    (latest.version > Version::parse(env!("CARGO_PKG_VERSION"))?).then_some(latest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    #[test]
    fn a_release_is_known_by_its_page() {
        for page in [
            "https://github.com/someone/moa/releases/tag/v0.10.2",
            "https://github.com/some-1/mo_a.x/releases/tag/v0.10.2",
        ] {
            let release = Release::parse(page).unwrap();
            assert_eq!(release.page(), page);
            assert_eq!(release.version().to_string(), "0.10.2");
        }
        for page in [
            "",
            "https://github.com/someone/moa/releases",
            "http://github.com/someone/moa/releases/tag/v0.1.1",
            "file://github.com/someone/moa/releases/tag/v0.1.1",
            "https://example.com/someone/moa/releases/tag/v0.1.1",
            "https://github.com.example.com/someone/moa/releases/tag/v0.1.1",
            "https://github.com@example.com/someone/moa/releases/tag/v0.1.1",
            "https://github.com/moa/releases/tag/v0.1.1",
            "https://github.com//moa/releases/tag/v0.1.1",
            "https://github.com/someone//releases/tag/v0.1.1",
            "https://github.com/someone/moa/moa/releases/tag/v0.1.1",
            "https://github.com/someone/moa?/releases/tag/v0.1.1",
            "https://github.com/someone/moa/releases/tag/v0.1.1/moa.exe",
            "https://github.com/someone/moa/releases/tag/v0.1.1?a",
            " https://github.com/someone/moa/releases/tag/v0.1.1",
        ] {
            assert_eq!(Release::parse(page), None, "{page}");
        }
    }

    #[test]
    fn versions_have_three_numbers_and_an_order() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("0.10.0") > version("0.9.0"));
        assert!(version("1.0.0") > version("0.99.99"));
        for text in [
            "",
            "0.2",
            "0.2.0.1",
            "0.2.0-beta",
            "0.2.x",
            "0.+2.0",
            "0.02.0",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_a_newer_release_is_found() {
        let page = "https://github.com/someone/moa/releases/tag/v999.0.0";
        let json = r#"{
            "author": {"html_url": "https://github.com/a/b/releases/tag/v999.0.1"},
            "body": "\"html_url\": \"https://github.com/a/b/releases/tag/v999.0.2\" 새 버전",
            "html_url": "https://github.com/someone/moa/releases/tag/v999.0.0",
            "assets": [{"html_url": "https://github.com/a/b/releases/tag/v999.0.3"}]
        }"#;
        assert_eq!(newer_in(&json.into()), Release::parse(page));
        let own = concat!("v", env!("CARGO_PKG_VERSION"));
        for json in [
            "",
            "[]",
            "{}",
            &json[..json.len() - 1],
            &json.replace("v999.0.0", own),
            &json.replace("v999.0.0", "v0.0.1"),
            r#"{"html_url": 1}"#,
            r#"{"html_url": null}"#,
            r#"{"html_url": "https://github.com/someone"}"#,
            r#"{"author": {"html_url": "https://github.com/a/b/releases/tag/v999.0.0"}}"#,
        ] {
            assert_eq!(newer_in(&json.into()), None, "{json}");
        }
    }

    #[test]
    fn only_the_first_window_of_a_day_looks() {
        let folder = env::temp_dir().join(format!("moa-update-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert!(is_due(&folder));
        assert!(!is_due(&folder));
        let stamp = fs::File::options()
            .write(true)
            .open(folder.join(STAMP))
            .unwrap();
        for time in [SystemTime::now() - DAY, SystemTime::now() + DAY] {
            stamp.set_modified(time).unwrap();
            assert!(is_due(&folder), "{time:?}");
            assert!(!is_due(&folder), "{time:?}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
