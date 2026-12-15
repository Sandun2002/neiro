use std::sync::OnceLock;

use regex::Regex;

use crate::models::LyricLine;

fn tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?\]").expect("valid lrc regex"))
}

/// Parses standard LRC text into sorted `LyricLine` entries.
/// Supports `[mm:ss.xx]` (centiseconds), `[mm:ss.xxx]` (milliseconds), `[mm:ss]`,
/// and multiple timestamps per line. Ignores metadata headers like `[ar:...]` or `[offset:...]`.
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let re = tag_regex();
    let mut lines = Vec::new();

    for raw_line in raw.lines() {
        let mut timestamps = Vec::new();
        let mut last_end = 0usize;

        for caps in re.captures_iter(raw_line) {
            let Some(full) = caps.get(0) else {
                continue;
            };
            let mins: i64 = caps
                .get(1)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let secs: i64 = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let frac_ms: i64 = match caps.get(3).map(|m| m.as_str()) {
                Some(f) if f.len() == 1 => f.parse::<i64>().unwrap_or(0) * 100,
                Some(f) if f.len() == 2 => f.parse::<i64>().unwrap_or(0) * 10,
                Some(f) => f[..3].parse::<i64>().unwrap_or(0),
                None => 0,
            };

            let time_ms = mins * 60_000 + secs * 1_000 + frac_ms;
            timestamps.push(time_ms);
            last_end = full.end();
        }

        if timestamps.is_empty() {
            continue;
        }

        let text = raw_line[last_end..].trim().to_string();
        for time_ms in timestamps {
            lines.push(LyricLine {
                time_ms,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_timestamp_and_centiseconds_and_sorts() {
        let sample = "\
[ti:Midnight Signal]
[ar:Kairo]
[offset:0]
[00:45.50][00:12.34]Refrain line
[00:05.123]Intro line
[01:02.5]Second verse
";
        let parsed = parse_lrc(sample);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].time_ms, 5_123);
        assert_eq!(parsed[0].text, "Intro line");
        assert_eq!(parsed[1].time_ms, 12_340);
        assert_eq!(parsed[1].text, "Refrain line");
        assert_eq!(parsed[2].time_ms, 45_500);
        assert_eq!(parsed[2].text, "Refrain line");
        assert_eq!(parsed[3].time_ms, 62_500);
        assert_eq!(parsed[3].text, "Second verse");
    }
}
