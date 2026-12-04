//! Command-line flags, mostly for screenshots and measurements.

use crate::nav::Section;

pub const USAGE: &str = "bolli-desktop [--section NAME] [--play CHANNEL|URL] [--focus ROW,COL] [--size WxH] [--jpg] [--stats] [--quit-after SECS]

  --section NAME     open on Forside, Live, Guide, Sog, Konto or Indstillinger
  --play CHANNEL     play a live channel by title (dr1, dr2, ...) or an HLS address at start
  --focus ROW,COL    focus a tile at start
  --size WxH         window size in logical pixels (default 1280x720)
  --jpg              ask DR's image server for JPEG instead of WebP
  --stats            print player stats to stderr every 5 s
  --quit-after SECS  quit after SECS seconds (measurements)
";

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub section: Section,
    pub play: Option<String>,
    pub focus: Option<(usize, usize)>,
    pub width: f32,
    pub height: f32,
    pub jpg: bool,
    pub stats: bool,
    pub quit_after: Option<u64>,
    pub help: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { section: Section::Forside, play: None, focus: None, width: 1280.0, height: 720.0, jpg: false, stats: false, quit_after: None, help: false }
    }
}

fn pair<T: std::str::FromStr>(v: &str, sep: char) -> Option<(T, T)> {
    let (a, b) = v.split_once(sep)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--section" => {
                let v = val("--section")?;
                o.section = Section::parse(&v).ok_or_else(|| format!("unknown section {v}"))?;
            }
            "--play" => o.play = Some(val("--play")?),
            "--focus" => {
                let v = val("--focus")?;
                o.focus = Some(pair(&v, ',').ok_or_else(|| format!("--focus wants ROW,COL, got {v}"))?);
            }
            "--size" => {
                let v = val("--size")?;
                let (w, h): (f32, f32) = pair(&v, 'x').ok_or_else(|| format!("--size wants WxH, got {v}"))?;
                (o.width, o.height) = (w, h);
            }
            "--quit-after" => {
                let v = val("--quit-after")?;
                o.quit_after = Some(v.parse().map_err(|_| format!("--quit-after wants seconds, got {v}"))?);
            }
            "--jpg" => o.jpg = true,
            "--stats" => o.stats = true,
            "-h" | "--help" => o.help = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Options, String> {
        parse(s.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_flags() {
        let o = p("--section live --play dr1 --focus 1,3 --size 1600x900 --stats --quit-after 60 --jpg").unwrap();
        assert_eq!(o.section, Section::Live);
        assert_eq!(o.play.as_deref(), Some("dr1"));
        assert_eq!(o.focus, Some((1, 3)));
        assert_eq!((o.width, o.height), (1600.0, 900.0));
        assert!(o.stats && o.jpg);
        assert_eq!(o.quit_after, Some(60));
        assert_eq!(p("").unwrap(), Options::default());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(p("--section nowhere").is_err());
        assert!(p("--size big").is_err());
        assert!(p("--play").is_err());
        assert!(p("--frobnicate").is_err());
    }
}
