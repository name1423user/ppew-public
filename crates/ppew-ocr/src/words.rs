//! Windows の単語ごとの結果を行にまとめる（OS に依存しないので Mac でもテストする）。

/// 単語をつなぐ。Windows は日本語も単語に分けて返すので、両側が ASCII のときだけ空白を入れる
/// （日本語の間に空白があると、文字の層の検索で語が見つからない）。
pub fn join(words: &[String]) -> String {
    let mut text = String::new();
    for word in words {
        if text.ends_with(|c: char| c.is_ascii()) && word.starts_with(|c: char| c.is_ascii()) {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

/// 単語の枠（画素、左上原点の [x, y, 幅, 高さ]）をまとめて、`Line` の座標の [x, y, 幅, 高さ] にする。
/// `angle` は OcrResult.TextAngle（度）。枠を画像の中心の周りに時計回りに回すと元の画像に重なる。
pub fn bounds(words: &[[f64; 4]], angle: f64, (width, height): (f64, f64)) -> Option<[f64; 4]> {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (cx, cy) = (width / 2.0, height / 2.0);
    let mut corners = words.iter().flat_map(|&[x, y, w, h]| {
        [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(x, y)| {
            let (dx, dy) = (x - cx, y - cy);
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        })
    });
    let first = corners.next()?;
    let (min, max) = corners.fold((first, first), |(min, max), (x, y)| {
        ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)))
    });
    let x = |v: f64| (v / width).clamp(0.0, 1.0);
    let y = |v: f64| (v / height).clamp(0.0, 1.0);
    Some([
        x(min.0),
        1.0 - y(max.1),
        x(max.0) - x(min.0),
        y(max.1) - y(min.1),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_japanese_without_spaces() {
        let words = ["今", "日", "は", "Hello", "World", "2", "版"].map(String::from);
        assert_eq!(join(&words), "今日はHello World 2版");
    }

    fn close(a: Option<[f64; 4]>, b: [f64; 4]) -> bool {
        a.is_some_and(|a| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9))
    }

    #[test]
    fn bounds_flip_to_bottom_left() {
        let words = [[20.0, 10.0, 30.0, 20.0], [60.0, 15.0, 40.0, 25.0]];
        let got = bounds(&words, 0.0, (200.0, 100.0));
        assert!(close(got, [0.1, 0.6, 0.4, 0.3]));
        assert_eq!(bounds(&[], 0.0, (200.0, 100.0)), None);
    }

    #[test]
    fn bounds_rotate_clockwise_around_center() {
        // 中心の右にある枠は、時計回りに 90 度回すと中心の下に来る
        let got = bounds(&[[150.0, 90.0, 20.0, 20.0]], 90.0, (200.0, 200.0));
        assert!(close(got, [0.45, 0.15, 0.1, 0.1]));
    }
}
