//! 動画・音声の再生器（D-033）。macOS だけ AVPlayer。ほかの OS は再生器を作れない（`Player::open` は常に `None`）。
//! どちらも同じ形の API を出し、macOS の型は外に出さない。

use std::path::Path;

use gpui::{Bounds, Pixels, Window};

/// 再生器の様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ok,
    Failed,
    Ended,
}

/// 再生が終わったか。長さがまだ分からない間（無効・0 以下）は終わりと見なさない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_ended(duration_valid: bool, duration: f64, current: f64) -> bool {
    duration_valid && duration > 0.0 && current >= duration
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_av_foundation::{
        AVPlayer, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput,
    };
    use objc2_core_foundation::CFRetained;
    use objc2_core_media::{CMTime, CMTimeFlags};
    use objc2_core_video::{CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange};
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

    pub const AVAILABLE: bool = true;

    pub struct Player {
        player: Retained<AVPlayer>,
        item: Retained<AVPlayerItem>,
        output: Option<Retained<AVPlayerItemVideoOutput>>,
        frame: Option<CFRetained<CVPixelBuffer>>,
    }

    fn zero() -> CMTime {
        CMTime {
            value: 0,
            timescale: 600,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        }
    }

    impl Player {
        /// ローカルのファイルから作る。主スレッド以外・URL にできない・などは `None`（再生できません）。
        pub fn open(path: &Path, video: bool) -> Option<Self> {
            // mutants: untested — AVFoundation（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            let mtm = MainThreadMarker::new()?;
            let path = NSString::from_str(path.to_str()?);
            // SAFETY: AVFoundation の呼び出し。引数はローカルのパスから作った NSURL だけ（ネットワークの URL は渡さない）。
            unsafe {
                let url = NSURL::fileURLWithPath(&path);
                let item = AVPlayerItem::playerItemWithURL(&url, mtm);
                let output = video.then(|| {
                    // kCVPixelBufferPixelFormatTypeKey の値。GPUI の surface は 420YpCbCr8BiPlanarFullRange だけ描ける。
                    let key = NSString::from_str("PixelFormatType");
                    let fmt = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
                    let attrs: Retained<NSDictionary<NSString, AnyObject>> =
                        NSDictionary::from_slices(&[&*key], &[&*fmt as &AnyObject]);
                    let out = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                        AVPlayerItemVideoOutput::alloc(),
                        Some(&attrs),
                    );
                    item.addOutput(&out);
                    out
                });
                let player = AVPlayer::playerWithPlayerItem(Some(&item), mtm);
                Some(Self {
                    player,
                    item,
                    output,
                    frame: None,
                })
            }
        }

        pub fn play(&self) {
            // SAFETY: 生きている AVPlayer への単純なメッセージ。
            // mutants: untested — AVFoundation の AVPlayer（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            unsafe { self.player.play() }
        }

        pub fn pause(&self) {
            // SAFETY: 同上。
            // mutants: untested — AVFoundation の AVPlayer（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            unsafe { self.player.pause() }
        }

        pub fn rewind(&self) {
            // SAFETY: 同上。
            // mutants: untested — AVFoundation の AVPlayer（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            unsafe {
                self.player.seekToTime(zero());
                self.player.play();
            }
        }

        pub fn health(&self) -> Health {
            // SAFETY: 読み取りだけ。
            unsafe {
                // mutants: untested — AVPlayerItem の状態（実機が要る）。手動確認待ち
                if self.item.status() == AVPlayerItemStatus::Failed {
                    return Health::Failed;
                }
                let (d, t) = (self.item.duration(), self.player.currentTime());
                // 長さがまだ分からない間（無効な値）は終わりと見なさない。
                if is_ended(
                    d.flags.contains(CMTimeFlags::Valid),
                    d.seconds(),
                    t.seconds(),
                ) {
                    return Health::Ended;
                }
            }
            Health::Ok
        }

        /// 最新のフレームを `bounds` に描く（音声は何もしない）。新しいフレームが無ければ前のものを描き続ける。
        pub fn paint_frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
            // mutants: untested — AVFoundation の AVPlayer（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            let Some(out) = &self.output else {
                return;
            };
            // SAFETY: 出力の読み取り。戻りは呼び出し側が所有する PixelBuffer。
            let new = unsafe {
                let t = self.player.currentTime();
                out.hasNewPixelBufferForItemTime(t)
                    .then(|| {
                        out.copyPixelBufferForItemTime_itemTimeForDisplay(t, std::ptr::null_mut())
                    })
                    .flatten()
            };
            if let Some(buf) = new {
                // SAFETY: AV の copy 系は +1 の所有を返す。objc2 の retain/release と CF のものは同じなので、そのまま CF の所有に渡す。
                let raw = Retained::into_raw(buf);
                self.frame =
                    std::ptr::NonNull::new(raw).map(|p| unsafe { CFRetained::from_raw(p) });
            }
            if let Some(f) = &self.frame {
                window.paint_surface(bounds, f.clone());
            }
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            // SAFETY: 止めてから捨てる（スライドを離れたら音を残さない）。
            // mutants: untested — AVFoundation の AVPlayer（実機の主スレッドと動画ファイルが要る）。手動確認待ち
            unsafe { self.player.pause() }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{AVAILABLE, Player};

/// ほかの OS（Windows）: 再生器は作れない。macOS の型を漏らさないよう、同じ形の空の型を置く。
#[cfg(not(target_os = "macos"))]
mod none {
    use super::*;

    pub const AVAILABLE: bool = false;

    /// 作れない型（`open` は常に `None`）。
    pub struct Player(std::convert::Infallible);

    impl Player {
        pub fn open(_: &Path, _: bool) -> Option<Self> {
            // mutants: untested — 作れない型（Infallible）の ほかの OS 専用。`None` を返すことは Linux・Windows のテストで固定
            None
        }
        pub fn play(&self) {
            // mutants: untested — 作れない型（Infallible）なので呼べない
            match self.0 {}
        }
        pub fn pause(&self) {
            // mutants: untested — 作れない型（Infallible）なので呼べない
            match self.0 {}
        }
        pub fn rewind(&self) {
            // mutants: untested — 作れない型（Infallible）なので呼べない
            match self.0 {}
        }
        pub fn health(&self) -> Health {
            // mutants: untested — 作れない型（Infallible）なので呼べない
            match self.0 {}
        }
        pub fn paint_frame(&mut self, _: Bounds<Pixels>, _: &mut Window) {
            // mutants: untested — 作れない型（Infallible）なので呼べない
            match self.0 {}
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub use none::{AVAILABLE, Player};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ended_needs_valid_positive_duration_and_reaching_it() {
        assert!(is_ended(true, 10.0, 10.0));
        assert!(is_ended(true, 10.0, 11.0));
        assert!(!is_ended(true, 10.0, 9.9));
        assert!(!is_ended(false, 10.0, 11.0));
        assert!(!is_ended(true, 0.0, 0.0));
        assert!(!is_ended(true, -1.0, 0.0));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn no_player_on_this_os() {
        const { assert!(!AVAILABLE) };
        assert!(Player::open(Path::new("x.mp4"), true).is_none());
    }
}
