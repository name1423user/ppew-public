//! 設定（`settings.toml`、置き場所は `recent::app_dir`）。いまの欄はコメントの作者名だけ（D-020 の TBD-008 = A）。
//!
//! 依存を足さないため、TOML は `author_name = "…"` の1行だけを読み書きする。ほかの行は読んだまま残す。
//! shortcut: 基本の文字列（"…"）とリテラル文字列（'…'）だけ。欄が増えたら TOML の crate を検討する。
//! 作者名は個人の情報なので、ログやエラーの文言に入れない。

use std::io;
use std::path::Path;

use super::line_input::LineInput;

pub const FILE: &str = "settings.toml";
const KEY: &str = "author_name";
/// 作者名が未設定のときの案内（SPEC 5章 第2段階のエッジケース）。
pub const ASK_AUTHOR: &str = "作者名を入力してください";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// コメントの作者名。空なら追加のときに入力を求める。
    pub author_name: String,
}

/// `"…"` の中身を戻す（閉じていない・壊れた書き方は `None`）。
fn unquote(v: &str) -> Option<String> {
    let v = v.trim();
    if let Some(rest) = v.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some(rest[..end].to_string());
    }
    let mut chars = v.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `author_name = …` の行なら値の部分。
fn value_of(line: &str) -> Option<&str> {
    let (k, v) = line.split_once('=')?;
    (k.trim() == KEY).then_some(v)
}

/// 読めない行・壊れた値は無視する（初回起動・手で壊した設定でも起動できるように）。
pub fn parse(text: &str) -> Settings {
    let author_name = text
        .lines()
        .filter_map(value_of)
        .find_map(unquote)
        .unwrap_or_default();
    Settings {
        author_name: author_name.trim().to_string(),
    }
}

/// `old`（読んだ設定ファイルの中身）の作者名の行だけを置き換える。無ければ末尾に足す。
pub fn serialize(old: &str, s: &Settings) -> String {
    let line = format!("{KEY} = {}", quote(&s.author_name));
    let mut out = String::new();
    let mut done = false;
    for l in old.lines() {
        if value_of(l).is_some() {
            if !done {
                out.push_str(&line);
                out.push('\n');
                done = true;
            }
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

pub fn load_from(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join(FILE))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// 一時ファイルに書いてから差し替える。
pub fn save_in(dir: &Path, s: &Settings) -> io::Result<()> {
    let old = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, serialize(&old, s))?;
    std::fs::rename(tmp, dir.join(FILE))
}

pub fn load() -> Settings {
    super::recent::app_dir()
        .map(|d| load_from(&d))
        .unwrap_or_default()
}

pub fn save(s: &Settings) -> io::Result<()> {
    match super::recent::app_dir() {
        Some(d) => save_in(&d, s),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "設定の置き場所が分かりません",
        )),
    }
}

/// コメントを足すときの作者名の決まり。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Author {
    /// 設定にある名前で足す。
    Ready(String),
    /// 空なので入力を求める（`ASK_AUTHOR` と入力欄を出す）。
    Ask(AuthorPrompt),
}

pub fn author_for_new(s: &Settings) -> Author {
    match s.author_name.trim() {
        "" => Author::Ask(AuthorPrompt::default()),
        name => Author::Ready(name.to_string()),
    }
}

/// 作者名の入力欄。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorPrompt {
    pub input: LineInput,
}

impl AuthorPrompt {
    /// 確定。空（空白だけ・変換中だけを含む）なら `Err(ASK_AUTHOR)` で欄を残す。
    /// 通れば `settings` に入れる（保存は呼ぶ側が `save`）。
    pub fn confirm(&self, settings: &mut Settings) -> Result<String, &'static str> {
        let name = self.input.committed().trim().to_string();
        if name.is_empty() {
            return Err(ASK_AUTHOR);
        }
        settings.author_name = name.clone();
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_parse_and_broken_input() {
        assert_eq!(parse("").author_name, "");
        assert_eq!(
            parse("author_name = \"山田 花子\"").author_name,
            "山田 花子"
        );
        assert_eq!(parse("  author_name='a\\b'  ").author_name, "a\\b");
        assert_eq!(
            parse("author_name = \"a\\\"b\\u0041\"").author_name,
            "a\"bA"
        );
        // 閉じていない・知らない書き方・別の欄は空。
        assert_eq!(parse("author_name = \"abc").author_name, "");
        assert_eq!(parse("author_name = abc").author_name, "");
        assert_eq!(parse("author = \"x\"").author_name, "");
        assert_eq!(parse("author_name = \"\\q\"").author_name, "");
    }

    #[test]
    fn settings_serialize_keeps_other_lines() {
        let s = Settings {
            author_name: "a\"b\\c\n".into(),
        };
        let old = "# メモ\nother = 1\nauthor_name = \"old\"\nauthor_name = \"dup\"\n";
        let out = serialize(old, &s);
        assert_eq!(
            out,
            "# メモ\nother = 1\nauthor_name = \"a\\\"b\\\\c\\u000A\"\n"
        );
        assert_eq!(parse(&out).author_name, "a\"b\\c");
        assert_eq!(serialize("", &s).lines().count(), 1);
    }

    #[test]
    fn settings_save_and_load_in_dir() {
        let dir = std::env::temp_dir().join(format!("ppew-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_from(&dir), Settings::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "x = 2\n").unwrap();
        let s = Settings {
            author_name: "作者".into(),
        };
        save_in(&dir, &s).unwrap();
        assert_eq!(load_from(&dir), s);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.starts_with("x = 2\n"));
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_author_asks_when_empty() {
        let mut s = Settings::default();
        let Author::Ask(mut p) = author_for_new(&s) else {
            panic!("空なら入力を求める");
        };
        assert_eq!(p.confirm(&mut s), Err(ASK_AUTHOR));
        p.input.replace(None, "   ");
        assert_eq!(p.confirm(&mut s), Err(ASK_AUTHOR));
        p.input = LineInput::new("");
        p.input.set_marked(None, "やま");
        assert_eq!(p.confirm(&mut s), Err(ASK_AUTHOR), "変換中は確定しない");
        p.input.unmark();
        assert_eq!(p.confirm(&mut s), Ok("やま".into()));
        assert_eq!(s.author_name, "やま");
        assert_eq!(author_for_new(&s), Author::Ready("やま".into()));
        s.author_name = "  ".into();
        assert!(matches!(author_for_new(&s), Author::Ask(_)));
    }
}
