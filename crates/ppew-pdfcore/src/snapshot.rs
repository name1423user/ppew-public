//! ファイル全体を書き換える操作（ページ操作・文字の編集・OCR・署名、AC-023）の元に戻す。
//! 操作の前後のバイト列（スナップショット）を一本の鎖で持つ。200 回まで、合計のメモリに上限あり。

use crate::load::Limits;
use crate::save::{SaveError, has_signatures, has_signatures_with_password};
use std::collections::VecDeque;
use std::sync::Arc;

/// 元に戻せる回数（注釈の `edit::MAX_HISTORY` と同じ）。
pub const MAX_STEPS: usize = crate::edit::MAX_HISTORY;
/// 持つバイト列の合計の上限（アプリ全体の 500MB より十分小さく）。
pub const MAX_BYTES: usize = 256 * 1024 * 1024;

/// `states[cursor]` がいまのファイル。左が undo、右が redo。
#[derive(Debug, Default)]
pub struct FileHistory {
    states: VecDeque<Arc<Vec<u8>>>,
    cursor: usize,
}

impl FileHistory {
    pub fn new() -> Self {
        Self::default()
    }

    fn total(&self) -> usize {
        self.states.iter().map(|s| s.len()).sum()
    }

    /// 操作を記録する。`before` がいまの鎖と違えば（外で変わった）鎖を作り直す。
    /// 上限（回数・メモリ）を超える分は古い方から捨てる。1回分すら入らなければ記録せず `false`。
    pub fn record(&mut self, before: Arc<Vec<u8>>, after: Arc<Vec<u8>>) -> bool {
        let same = self.states.get(self.cursor).is_some_and(|s| **s == *before);
        if !same {
            self.states.clear();
            self.states.push_back(before);
            self.cursor = 0;
        } else {
            self.states.truncate(self.cursor + 1);
        }
        self.states.push_back(after);
        self.cursor = self.states.len() - 1;
        while self.states.len() > MAX_STEPS + 1 || self.total() > MAX_BYTES {
            if self.states.len() <= 2 {
                self.states.clear();
                self.cursor = 0;
                return false;
            }
            self.states.pop_front();
            self.cursor -= 1;
        }
        true
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.states.len()
    }

    /// 戻した先のバイト列を返す（ファイルへ書くのは呼び出し側。書けなければ [`Self::redo`] で鎖を戻す）。
    pub fn undo(&mut self) -> Option<Arc<Vec<u8>>> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        self.states.get(self.cursor).cloned()
    }

    pub fn redo(&mut self) -> Option<Arc<Vec<u8>>> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        self.states.get(self.cursor).cloned()
    }

    /// 戻す・やり直す前の確認用: 次に動かす先のバイト列（動かさない）。
    pub fn peek(&self, redo: bool) -> Option<&Arc<Vec<u8>>> {
        if redo {
            self.states.get(self.cursor + 1)
        } else {
            self.cursor.checked_sub(1).and_then(|c| self.states.get(c))
        }
    }

    pub fn clear(&mut self) {
        self.states.clear();
        self.cursor = 0;
    }
}

/// 戻す・やり直すと、いまのファイルの署名が確認できなくなるか。
/// 追記で付けた署名も、書き直した版へ戻すと消えるので、署名があれば警告する（書く前に聞く）。
pub fn step_breaks_signature(
    current: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<bool, SaveError> {
    match password {
        Some(p) => has_signatures_with_password(current, p, limits),
        None => has_signatures(current, limits),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(n: usize) -> Arc<Vec<u8>> {
        Arc::new(n.to_le_bytes().to_vec())
    }

    #[test]
    fn undo_then_redo_walks_the_chain() {
        let mut h = FileHistory::new();
        assert!(h.record(b(0), b(1)));
        assert!(h.record(b(1), b(2)));
        assert_eq!(h.undo(), Some(b(1)));
        assert_eq!(h.undo(), Some(b(0)));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(b(1)));
        assert_eq!(h.redo(), Some(b(2)));
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn new_operation_drops_redo() {
        let mut h = FileHistory::new();
        h.record(b(0), b(1));
        h.undo();
        h.record(b(0), b(9));
        assert!(!h.can_redo());
        assert_eq!(h.undo(), Some(b(0)));
    }

    #[test]
    fn external_change_restarts_the_chain() {
        let mut h = FileHistory::new();
        h.record(b(0), b(1));
        h.record(b(5), b(6));
        assert_eq!(h.undo(), Some(b(5)));
        assert_eq!(h.undo(), None);
    }

    #[test]
    fn exactly_200_steps_then_one_over_drops_the_oldest() {
        let mut h = FileHistory::new();
        for i in 0..MAX_STEPS {
            assert!(h.record(b(i), b(i + 1)));
        }
        let mut n = 0;
        while h.undo().is_some() {
            n += 1;
        }
        assert_eq!(n, MAX_STEPS);
        while h.redo().is_some() {}
        assert!(h.record(b(MAX_STEPS), b(MAX_STEPS + 1)));
        let mut last = None;
        let mut n = 0;
        while let Some(x) = h.undo() {
            last = Some(x);
            n += 1;
        }
        assert_eq!(n, MAX_STEPS);
        assert_eq!(last, Some(b(1)));
    }

    #[test]
    fn memory_cap_drops_old_and_refuses_a_single_oversized_step() {
        let mut h = FileHistory::new();
        let big = |v: u8| Arc::new(vec![v; MAX_BYTES / 3 + 1]);
        h.record(big(0), big(1));
        h.record(big(1), big(2));
        // 3 つ目の状態で上限を超える → 古い方が落ちる
        assert!(h.total() <= MAX_BYTES);
        assert!(h.can_undo());
        let mut h = FileHistory::new();
        let huge = Arc::new(vec![0u8; MAX_BYTES]);
        assert!(!h.record(huge.clone(), huge));
        assert!(!h.can_undo());
    }
}
