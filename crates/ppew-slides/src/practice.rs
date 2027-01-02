//! 練習の記録（UX-06）。1枚ごとの時間と予定を、アプリの設定フォルダの `practice.txt` だけに置く
//! （.pptx には書かない）。1行が `資料のパス\tスライドの部品名\t予定の秒\t記録の秒`（無しは `-`）。
//! shortcut: 資料の名前や場所を変えると記録は付いてこない。消した資料の行も残る（困ったら掃除を足す）。

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use ppew_core::model::Slide;

const FILE: &str = "practice.txt";
/// 予定を1回で変える秒数。
pub const STEP: u32 = 15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    pub plan: Option<u32>,
    pub actual: Option<u32>,
}

/// 資料1つ分。鍵は [`key`]。
pub type Log = BTreeMap<String, Times>;

/// スライドを見分ける名前。元の部品名（新しいスライドは番号）。
pub fn key(slide: &Slide, index: usize) -> String {
    if slide.source.part.is_empty() {
        format!("#{index}")
    } else {
        slide.source.part.clone()
    }
}

/// 練習中の計測。発表の画面が変わるたびに [`Recorder::tick`] を呼ぶ。
pub struct Recorder {
    current: usize,
    since: Instant,
    spent: BTreeMap<usize, Duration>,
    done: bool,
    finished: bool,
}

impl Recorder {
    pub fn new(first: usize, now: Instant) -> Self {
        Self {
            current: first,
            since: now,
            spent: BTreeMap::new(),
            done: false,
            finished: false,
        }
    }

    /// 今のスライドと「終わり」の画面かを渡す。「終わり」に着いた時だけ、スライドごとの秒を返す
    /// （途中でやめた練習は何も返さないので、前の記録が残る）。
    pub fn tick(&mut self, slide: usize, ended: bool, now: Instant) -> Option<Vec<(usize, u32)>> {
        if !self.done {
            *self.spent.entry(self.current).or_default() += now.duration_since(self.since);
        }
        self.since = now;
        self.current = slide;
        let finished = ended && !self.done;
        self.done = ended;
        self.finished |= finished;
        finished.then(|| self.seconds())
    }

    fn seconds(&self) -> Vec<(usize, u32)> {
        self.spent
            .iter()
            .map(|(&i, d)| (i, d.as_secs_f64().round() as u32))
            .collect()
    }

    /// 途中でやめた練習の、そこまでの秒。最後まで進んだ後や、1秒に満たないときは無し。
    pub fn partial(&mut self, now: Instant) -> Option<Vec<(usize, u32)>> {
        if self.finished {
            return None;
        }
        *self.spent.entry(self.current).or_default() += now.duration_since(self.since);
        self.since = now;
        let spent = self.seconds();
        spent.iter().any(|&(_, s)| s > 0).then_some(spent)
    }
}

/// 記録を入れ替える（予定はそのまま）。
pub fn set_record(log: &mut Log, record: impl IntoIterator<Item = (String, u32)>) {
    log.values_mut().for_each(|t| t.actual = None);
    for (k, secs) in record {
        log.entry(k).or_default().actual = Some(secs);
    }
}

/// 「予定を練習に合わせる」。
pub fn plan_from_record(log: &mut Log) {
    for t in log.values_mut() {
        t.plan = t.actual.or(t.plan);
    }
}

/// 予定を1段ふやす・へらす。予定が無ければ記録（無ければ 0）から。0 になったら予定なし。
pub fn nudge_plan(t: &mut Times, up: bool) {
    let from = t.plan.or(t.actual).unwrap_or(0);
    let to = if up {
        from.saturating_add(STEP)
    } else {
        from.saturating_sub(STEP)
    };
    t.plan = (to > 0).then_some(to);
}

/// 秒の表示「1:05」。
pub fn mmss(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// 予定との差「+0:05」「-0:10」。
pub fn diff_text(plan: u32, actual: u32) -> String {
    let sign = if actual >= plan { "+" } else { "-" };
    format!("{sign}{}", mmss(actual.abs_diff(plan)))
}

fn writable(s: &str) -> bool {
    !s.contains(['\t', '\n', '\r'])
}

pub fn load_from(dir: &Path, doc: &str) -> Log {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (d, slide, plan, actual) = (f.next()?, f.next()?, f.next()?, f.next()?);
            (d == doc).then(|| {
                let times = Times {
                    plan: plan.parse().ok(),
                    actual: actual.parse().ok(),
                };
                (slide.to_string(), times)
            })
        })
        .collect()
}

/// ほかの資料の行はそのままで、一時ファイルに書いて差し替える。
pub fn save_in(dir: &Path, doc: &str, log: &Log) -> io::Result<()> {
    if !writable(doc) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "このファイル名では記録を残せません",
        ));
    }
    let old = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut out: String = old
        .lines()
        .filter(|l| l.split('\t').next() != Some(doc))
        .map(|l| format!("{l}\n"))
        .collect();
    let num = |v: Option<u32>| v.map_or_else(|| "-".to_string(), |v| v.to_string());
    for (slide, t) in log.iter().filter(|(s, _)| writable(s)) {
        out.push_str(&format!(
            "{doc}\t{slide}\t{}\t{}\n",
            num(t.plan),
            num(t.actual)
        ));
    }
    std::fs::create_dir_all(dir)?;
    ppew_ui::files::replace_file(&dir.join(FILE), out.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practice_records_only_a_finished_run() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut r = Recorder::new(0, t);
        assert_eq!(r.tick(0, false, at(5)), None);
        assert_eq!(r.tick(1, false, at(10)), None);
        // 戻って足す。
        assert_eq!(r.tick(0, false, at(13)), None);
        assert_eq!(r.tick(1, false, at(15)), None);
        assert_eq!(r.tick(1, true, at(20)), Some(vec![(0, 12), (1, 8)]));
        // 「終わり」の画面にいる間の時間は数えない。
        assert_eq!(r.tick(1, true, at(60)), None);
        assert_eq!(r.tick(1, false, at(70)), None);
        assert_eq!(r.tick(1, true, at(71)), Some(vec![(0, 12), (1, 9)]));
    }

    #[test]
    fn practice_stopped_midway_keeps_the_time_spent() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut r = Recorder::new(0, t);
        r.tick(1, false, at(5));
        assert_eq!(r.partial(at(8)), Some(vec![(0, 5), (1, 3)]));
        assert_eq!(Recorder::new(0, t).partial(t), None);
        let mut done = Recorder::new(0, t);
        done.tick(0, true, at(4));
        assert_eq!(done.partial(at(9)), None);
    }

    #[test]
    fn practice_log_roundtrip_and_plan() {
        let dir = std::env::temp_dir().join(format!("ppew-practice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut log = Log::new();
        nudge_plan(log.entry("s1".into()).or_default(), true);
        set_record(&mut log, [("s2".to_string(), 70)]);
        save_in(&dir, "/a.pptx", &log).unwrap();
        save_in(&dir, "/b.pptx", &log).unwrap();
        assert_eq!(load_from(&dir, "/a.pptx"), log);
        plan_from_record(&mut log);
        assert_eq!(log["s2"].plan, Some(70));
        assert_eq!(log["s1"].plan, Some(STEP), "記録の無い枚の予定は残す");
        save_in(&dir, "/a.pptx", &log).unwrap();
        assert_eq!(load_from(&dir, "/a.pptx"), log);
        assert_eq!(load_from(&dir, "/b.pptx")["s2"].plan, None);
        assert!(save_in(&dir, "/x\ty", &log).is_err());
        let mut t = log["s1"];
        nudge_plan(&mut t, false);
        assert_eq!(t.plan, None);
        assert_eq!(diff_text(60, 65), "+0:05");
        assert_eq!(diff_text(70, 5), "-1:05");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
