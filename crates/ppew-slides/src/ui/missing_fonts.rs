//! 無いフォントの通知（AC-019）。フォントの差し替え一覧から通知バーの文言を作る。
//! 同じ資料では一度出したフォントを再び出さない。閉じた後に新しく見つかった分だけを出す。

use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct MissingFonts {
    /// この資料で一度でも通知したフォント名。
    seen: BTreeSet<String>,
    /// 通知バーに出している分（元の名前 → 代わりに使っている名前）。
    shown: BTreeMap<String, String>,
}

impl MissingFonts {
    /// 差し替え一覧（`FontSystem::substitutions()`）を取り込む。新しい分があれば真。
    pub fn update(&mut self, subs: &BTreeMap<String, String>) -> bool {
        let mut added = false;
        for (name, used) in subs {
            if !ppew_core::layout::same_metrics(name, used) && self.seen.insert(name.clone()) {
                self.shown.insert(name.clone(), used.clone());
                added = true;
            }
        }
        added
    }

    /// 通知バーを閉じる。閉じたフォントは同じ資料で再び出さない。
    pub fn dismiss(&mut self) {
        self.shown.clear();
    }

    /// 通知バーの文言。出すものが無ければ `None`。
    pub fn text(&self) -> Option<String> {
        if self.shown.is_empty() {
            return None;
        }
        let items: Vec<String> = self
            .shown
            .iter()
            .map(|(name, used)| format!("{name}（{used}で表示中）"))
            .collect();
        Some(format!("無いフォント: {}", items.join("、")))
    }
}

#[cfg(test)]
mod tests {
    use super::MissingFonts;
    use std::collections::BTreeMap;

    fn subs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn merges_dismisses_and_does_not_repeat() {
        let mut m = MissingFonts::default();
        assert!(!m.update(&subs(&[])));
        assert_eq!(m.text(), None);

        assert!(m.update(&subs(&[("Meiryo", "Noto Sans JP")])));
        assert_eq!(
            m.text().unwrap(),
            "無いフォント: Meiryo（Noto Sans JPで表示中）"
        );

        // 後から配置したスライドで増えた分はまとめて出す。
        assert!(m.update(&subs(&[
            ("Meiryo", "Noto Sans JP"),
            ("Aptos", "Noto Sans JP")
        ])));
        assert_eq!(
            m.text().unwrap(),
            "無いフォント: Aptos（Noto Sans JPで表示中）、Meiryo（Noto Sans JPで表示中）"
        );

        // 字幅の同じ代わりは知らせない。
        assert!(!m.update(&subs(&[("Calibri", "Carlito")])));

        // 閉じたら同じフォントでは再び出さない。
        m.dismiss();
        assert!(!m.update(&subs(&[
            ("Meiryo", "Noto Sans JP"),
            ("Aptos", "Noto Sans JP")
        ])));
        assert_eq!(m.text(), None);

        // 閉じた後に新しく見つかった分だけを出す。
        assert!(m.update(&subs(&[
            ("Arial", "Liberation Sans"),
            ("Aptos", "Noto Sans JP")
        ])));
        assert_eq!(
            m.text().unwrap(),
            "無いフォント: Arial（Liberation Sansで表示中）"
        );
    }
}
