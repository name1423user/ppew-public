#!/usr/bin/env python3
"""50枚・数十MB の計測用の資料を作る（AC-001 / 029 / 030 の bench 用。リポジトリには入れない）。

使い方: python3 scripts/make_big_deck.py <出力.pptx>
各スライドに題・箇条書き・表・図形と、圧縮の効かない写真相当の PNG（約 0.9MB、全体で約 46MB）を1枚置く。
本番の合否は ~/ppew-fixtures の実物（50枚・数十MB）で測る。
"""
import os
import struct
import sys
import zlib
from io import BytesIO

from pptx import Presentation
from pptx.enum.shapes import MSO_SHAPE
from pptx.util import Inches, Pt


def noise_png(width, height):
    """乱数の PNG（写真と同じく圧縮がほぼ効かない）。"""
    raw = b"".join(b"\x00" + os.urandom(width * 3) for _ in range(height))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 1)) + chunk(b"IEND", b"")


def main(out):
    prs = Presentation()
    for i in range(50):
        s = prs.slides.add_slide(prs.slide_layouts[1])
        s.shapes.title.text = f"スライド {i + 1}: 四半期の振り返りと次の計画"
        s.placeholders[1].text = "\n".join(
            f"箇条書き {k + 1}: 日本語と English が混ざった、折り返しのある長めの文章です。" for k in range(5)
        )
        s.shapes.add_picture(BytesIO(noise_png(640, 480)), Inches(6), Inches(4.5), Inches(3.5), Inches(2.6))
        rows, cols = 4, 4
        t = s.shapes.add_table(rows, cols, Inches(0.5), Inches(5), Inches(5), Inches(1.8)).table
        for r in range(rows):
            for c in range(cols):
                t.cell(r, c).text = f"{r}-{c} 値"
        for k in range(3):
            sh = s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Inches(6 + k), Inches(0.2), Inches(0.9), Inches(0.6))
            sh.text_frame.text = f"図{k}"
            sh.text_frame.paragraphs[0].runs[0].font.size = Pt(12)
    prs.save(out)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("使い方: make_big_deck.py <出力.pptx>")
    main(sys.argv[1])
