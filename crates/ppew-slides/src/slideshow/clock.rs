//! 発表者ツールの現在時刻（AC-039）。標準ライブラリには地方時が無く、依存も足さないので、
//! OS の関数（Unix の `localtime_r`、Windows の `GetLocalTime`）を直接呼ぶ。

/// 今の地方時の時と分。取れなければ `None`。
pub fn local_hm() -> Option<(u8, u8)> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    sys::local_hm_at(i64::try_from(now.as_secs()).ok()?)
}

/// 現在時刻の表示（「14:05」）。取れなければ「--:--」。
pub fn clock_text(hm: Option<(u8, u8)>) -> String {
    match hm {
        Some((h, m)) => format!("{h}:{m:02}"),
        None => "--:--".into(),
    }
}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_long};

    /// `struct tm`（glibc・macOS とも、9 つの int の後に tm_gmtoff と tm_zone）。
    /// 実物より小さいと書き込みがはみ出すので、後ろに余白を持たせる。
    #[repr(C)]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        wday: c_int,
        yday: c_int,
        isdst: c_int,
        gmtoff: c_long,
        zone: *const c_char,
        spare: [u64; 8],
    }

    unsafe extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }

    /// Unix 秒 `t` の地方時の時と分。
    pub(super) fn local_hm_at(t: i64) -> Option<(u8, u8)> {
        let mut tm = Tm {
            sec: 0,
            min: 0,
            hour: 0,
            mday: 0,
            mon: 0,
            year: 0,
            wday: 0,
            yday: 0,
            isdst: 0,
            gmtoff: 0,
            zone: std::ptr::null(),
            spare: [0; 8],
        };
        // SAFETY: `t` と `tm` は呼び出しの間だけ有効な自分の変数。localtime_r はスレッド安全。
        let r = unsafe { localtime_r(&t, &mut tm) };
        if r.is_null() {
            return None;
        }
        Some((u8::try_from(tm.hour).ok()?, u8::try_from(tm.min).ok()?))
    }
}

#[cfg(windows)]
mod sys {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(st: *mut SystemTime);
    }

    pub(super) fn local_hm_at(_t: i64) -> Option<(u8, u8)> {
        // mutants: untested — OS の時計（GetLocalTime）で、macOS・Linux の検査では build されない
        let mut st = SystemTime::default();
        // SAFETY: `st` は自分の変数で、GetLocalTime は書き込むだけ。
        unsafe { GetLocalTime(&mut st) };
        Some((u8::try_from(st.hour).ok()?, u8::try_from(st.minute).ok()?))
    }
}

#[cfg(not(any(unix, windows)))]
mod sys {
    pub(super) fn local_hm_at(_t: i64) -> Option<(u8, u8)> {
        // mutants: untested — unix でも windows でもない環境の代わりで、build されない
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presenter_view_clock() {
        assert_eq!(clock_text(Some((9, 5))), "9:05");
        assert_eq!(clock_text(Some((14, 30))), "14:30");
        assert_eq!(clock_text(None), "--:--");
        let (h, m) = local_hm().unwrap();
        assert!(h < 24 && m < 60);
    }

    /// 1分進めると分が1つ進む（時刻の読み方を数値で固定する。ずれは地方時の変わり目だけ）。
    #[cfg(unix)]
    #[test]
    fn presenter_view_clock_at() {
        // `local_hm` は今の秒の `local_hm_at`（分の変わり目をまたいだら取り直す）。
        let now = || {
            std::time::UNIX_EPOCH
                .elapsed()
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        };
        assert!((0..5).any(|_| local_hm() == sys::local_hm_at(now())));
        let t = 1_700_000_000; // 2023-11-14 の昼どき（ほぼどの地方でも夏時間の変わり目ではない）
        let min = |t| {
            let (h, m) = sys::local_hm_at(t).unwrap();
            u32::from(h) * 60 + u32::from(m)
        };
        assert_eq!((min(t + 60) + 1440 - min(t)) % 1440, 1);
        assert_eq!((min(t + 3600) + 1440 - min(t)) % 1440, 60);
    }
}
