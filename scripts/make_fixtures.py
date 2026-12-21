#!/usr/bin/env python3
"""自作の見本 .pptx を tests/fixtures/ に作る（人からもらった資料はリポジトリに入れないため）。

使い方: pip install python-pptx && python3 scripts/make_fixtures.py
生成物はコミットする。PowerPoint の出力そのものではないので、再現度の最終確認は ~/ppew-fixtures の実物で行う。
"""
import io
import struct
import zlib
from pathlib import Path


OUT = Path(__file__).resolve().parent.parent / "tests" / "fixtures"


def png(width, height, rgb):
    """単色の PNG（外部ファイルに頼らない）。"""
    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def basic():
    """文字・図形・画像・表・グループを1枚ずつ。"""
    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.util import Inches, Pt
    prs = Presentation()
    title = prs.slides.add_slide(prs.slide_layouts[0])
    title.shapes.title.text = "Forma 見本"
    title.placeholders[1].text = "自作の見本ファイル"

    s = prs.slides.add_slide(prs.slide_layouts[6])
    box = s.shapes.add_textbox(Inches(1), Inches(1), Inches(6), Inches(2))
    tf = box.text_frame
    tf.word_wrap = True
    tf.text = "日本語と English の混在した段落。長い文は折り返される。"
    p = tf.add_paragraph()
    r = p.add_run()
    r.text = "太字・赤・24pt"
    r.font.bold = True
    r.font.size = Pt(24)
    r.font.color.rgb = RGBColor(0xC0, 0x00, 0x00)

    s = prs.slides.add_slide(prs.slide_layouts[6])
    rect = s.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(1), Inches(1), Inches(3), Inches(2))
    rect.fill.solid()
    rect.fill.fore_color.rgb = RGBColor(0x2F, 0x6F, 0xBF)
    rect.text_frame.text = "四角形"
    oval = s.shapes.add_shape(MSO_SHAPE.OVAL, Inches(5), Inches(1), Inches(2), Inches(2))
    oval.rotation = 30
    s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Inches(1), Inches(4), Inches(3), Inches(1.5))
    s.shapes.add_picture(io.BytesIO(png(64, 48, (0x20, 0xA0, 0x60))), Inches(5), Inches(4), Inches(2), Inches(1.5))

    s = prs.slides.add_slide(prs.slide_layouts[6])
    rows, cols = 3, 3
    table = s.shapes.add_table(rows, cols, Inches(1), Inches(1), Inches(6), Inches(2)).table
    for r_ in range(rows):
        for c in range(cols):
            table.cell(r_, c).text = f"R{r_ + 1}C{c + 1}"

    s = prs.slides.add_slide(prs.slide_layouts[6])
    group = s.shapes.add_group_shape()
    group.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(1), Inches(1), Inches(1), Inches(1))
    group.shapes.add_shape(MSO_SHAPE.OVAL, Inches(3), Inches(1), Inches(1), Inches(1))
    prs.save(OUT / "basic.pptx")


def charts():
    """棒・折れ線・円・散布図（中に Excel が埋め込まれる。POC-003 / AC-009）。"""
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData, XyChartData
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.util import Inches
    prs = Presentation()
    data = CategoryChartData()
    data.categories = ["1月", "2月", "3月"]
    data.add_series("売上", (10, 20, 30))
    data.add_series("費用", (8, 12, 15))
    for kind in (XL_CHART_TYPE.COLUMN_CLUSTERED, XL_CHART_TYPE.LINE, XL_CHART_TYPE.PIE):
        s = prs.slides.add_slide(prs.slide_layouts[6])
        s.shapes.add_chart(kind, Inches(1), Inches(1), Inches(7), Inches(5), data)
    xy = XyChartData()
    series = xy.add_series("点")
    for x, y in ((1, 2), (2, 4), (3, 5)):
        series.add_data_point(x, y)
    s = prs.slides.add_slide(prs.slide_layouts[6])
    s.shapes.add_chart(XL_CHART_TYPE.XY_SCATTER, Inches(1), Inches(1), Inches(7), Inches(5), xy)
    prs.save(OUT / "charts.pptx")


def many_slides():
    """50枚（開く速さの計測用。AC-001 の本番は ~/ppew-fixtures の実物で測る）。"""
    from pptx import Presentation
    prs = Presentation()
    for i in range(50):
        s = prs.slides.add_slide(prs.slide_layouts[1])
        s.shapes.title.text = f"スライド {i + 1}"
        s.placeholders[1].text = "箇条書き1\n箇条書き2\n箇条書き3"
    prs.save(OUT / "50slides.pptx")


DSP = "http://schemas.microsoft.com/office/drawing/2008/diagram"
DGM = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"


def add_smartart(slide, x, y, cx, cy):
    """SmartArt の枠と、データ部品・描画済みの図形の部品（dsp:drawing）を足す。
    PowerPoint が要る lo / qs / cs 部品は省く（PPEW の読み取りの確認用。PowerPoint では開かない想定）。"""
    from lxml import etree
    from pptx.opc.package import Part
    from pptx.opc.packuri import PackURI

    pkg = slide.part.package
    boxes = "".join(
        f"""<dsp:sp modelId="{{0000000{i}-0000-0000-0000-000000000000}}">
  <dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr>
  <dsp:spPr><a:xfrm><a:off x="{i * 1600000}" y="0"/><a:ext cx="1400000" cy="900000"/></a:xfrm>
    <a:prstGeom prst="chevron"><a:avLst/></a:prstGeom>
    <a:solidFill><a:srgbClr val="4472C4"/></a:solidFill></dsp:spPr>
  <dsp:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="ja-JP" sz="1400"/><a:t>手順{i + 1}</a:t></a:r></a:p></dsp:txBody>
</dsp:sp>"""
        for i in range(3)
    )
    drawing = Part(
        PackURI("/ppt/diagrams/drawing1.xml"),
        "application/vnd.ms-office.drawingml.diagramDrawing+xml",
        pkg,
        f"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<dsp:drawing xmlns:dgm="{DGM}" xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree>
<dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>
{boxes}</dsp:spTree></dsp:drawing>""".encode(),
    )
    drawing_rid = slide.part.relate_to(drawing, "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing")
    data = Part(
        PackURI("/ppt/diagrams/data1.xml"),
        "application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml",
        pkg,
        f"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{A}"><dgm:ptLst/><dgm:cxnLst/><dgm:bg/><dgm:whole/>
<dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram">
<dsp:dataModelExt xmlns:dsp="{DSP}" relId="{drawing_rid}" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/>
</a:ext></dgm:extLst></dgm:dataModel>""".encode(),
    )
    dm_rid = slide.part.relate_to(data, f"{R}/diagramData")
    frame = etree.fromstring(
        f"""<p:graphicFrame xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}">
<p:nvGraphicFramePr><p:cNvPr id="100" name="SmartArt"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
<p:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></p:xfrm>
<a:graphic><a:graphicData uri="{DGM}"><dgm:relIds xmlns:dgm="{DGM}" r:dm="{dm_rid}" r:lo="" r:qs="" r:cs=""/></a:graphicData></a:graphic>
</p:graphicFrame>"""
    )
    slide.shapes._spTree.append(frame)


def fidelity():
    """表示の再現度の確認用（M2-T01）: 影・グラデーション・切り抜き・形・自由形状の弧・SmartArt・無いフォント。"""
    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.util import Inches
    from lxml import etree

    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[6])
    # 1: 外側の影つきの四角形
    shadowed = s.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(0.5), Inches(0.5), Inches(2), Inches(1))
    shadowed.fill.solid()
    shadowed.fill.fore_color.rgb = RGBColor(0xFF, 0xFF, 0xFF)
    shadowed._element.spPr.append(
        etree.fromstring(
            f'<a:effectLst xmlns:a="{A}"><a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl">'
            '<a:srgbClr val="000000"><a:alpha val="40000"/></a:srgbClr></a:outerShdw></a:effectLst>'
        )
    )
    # 2: 2色のグラデーション（python-pptx の 90 度は反時計回りなので ang=270度、下→上）
    grad = s.shapes.add_shape(MSO_SHAPE.OVAL, Inches(3), Inches(0.5), Inches(2), Inches(1))
    grad.fill.gradient()
    grad.fill.gradient_angle = 90
    grad.fill.gradient_stops[0].color.rgb = RGBColor(0xFF, 0x00, 0x00)
    grad.fill.gradient_stops[1].color.rgb = RGBColor(0x00, 0x00, 0xFF)
    # 3: 左右を10%ずつ切り抜いた画像
    pic = s.shapes.add_picture(io.BytesIO(png(64, 48, (0x20, 0xA0, 0x60))), Inches(5.5), Inches(0.5), Inches(2), Inches(1.5))
    pic.crop_left = 0.1
    pic.crop_right = 0.1
    # 4〜6: 四角形以外のプリセット形状とコネクタ
    s.shapes.add_shape(MSO_SHAPE.CHEVRON, Inches(0.5), Inches(2.5), Inches(2), Inches(1))
    s.shapes.add_shape(MSO_SHAPE.RIGHT_ARROW, Inches(3), Inches(2.5), Inches(2), Inches(1))
    s.shapes.add_connector(2, Inches(5.5), Inches(2.5), Inches(7.5), Inches(3.5))  # MSO_CONNECTOR.ELBOW
    # 7: 弧（arcTo）を含む自由形状（半円）
    s.shapes._spTree.append(
        etree.fromstring(
            f"""<p:sp xmlns:p="{P}" xmlns:a="{A}"><p:nvSpPr><p:cNvPr id="50" name="Arc"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
<p:spPr><a:xfrm><a:off x="457200" y="3657600"/><a:ext cx="1828800" cy="914400"/></a:xfrm>
<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/>
<a:pathLst><a:path w="200" h="100"><a:moveTo><a:pt x="0" y="100"/></a:moveTo>
<a:arcTo wR="100" hR="100" stAng="10800000" swAng="10800000"/><a:close/></a:path></a:pathLst></a:custGeom>
<a:solidFill><a:srgbClr val="FFC000"/></a:solidFill></p:spPr></p:sp>"""
        )
    )
    # 8: 端末に無いフォント（AC-019。保存後も名前が残ることを確かめる）
    box = s.shapes.add_textbox(Inches(3), Inches(4), Inches(4), Inches(1))
    run = box.text_frame.paragraphs[0].add_run()
    run.text = "無いフォントの文字"
    run.font.name = "Forma Missing Font"
    # 東アジアの文字のフォント名も無い名前にする（保存後に latin/ea とも元のままか確かめる、AC-019）
    ea = run.font._rPr.get_or_add_latin().makeelement("{http://schemas.openxmlformats.org/drawingml/2006/main}ea", {"typeface": "Forma Missing EA"})
    run.font._rPr.get_or_add_latin().addnext(ea)
    # 2枚目: SmartArt（描画済みの図形で表示する）
    s = prs.slides.add_slide(prs.slide_layouts[6])
    add_smartart(s, Inches(1), Inches(1), Inches(6), Inches(1.5))
    prs.save(OUT / "fidelity.pptx")


def _effect(ctn_id, preset, cls, subtype, node, spid, dur):
    """主シーケンスの効果1つ（PowerPoint が書く形）。"""
    return f"""<p:par><p:cTn id="{ctn_id}" presetID="{preset}" presetClass="{cls}" presetSubtype="{subtype}" fill="hold" nodeType="{node}">
<p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>
<p:set><p:cBhvr><p:cTn id="{ctn_id + 1}" dur="1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn>
<p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>
<p:to><p:strVal val="visible"/></p:to></p:set>
<p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="{ctn_id + 2}" dur="{dur}"/><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:animEffect>
</p:childTnLst></p:cTn></p:par>"""


def _group(ctn_id, delay, effects):
    return f"""<p:par><p:cTn id="{ctn_id}" fill="hold"><p:stCondLst><p:cond delay="{delay}"/></p:stCondLst>
<p:childTnLst>{effects}</p:childTnLst></p:cTn></p:par>"""


def _set_transition(slide, xml):
    """`p:clrMapOvr` の後（`p:timing` より前）に画面切り替えを入れる。"""
    from lxml import etree

    el = etree.fromstring(xml)
    sld = slide._element
    anchor = sld.find(f"{{{P}}}clrMapOvr")
    if anchor is None:
        anchor = sld.find(f"{{{P}}}cSld")
    anchor.addnext(el)


def animation():
    """発表の確認用（M2-T04、AC-015 / AC-016）: 画面切り替え3種、登場アニメーション、動かさない種類、動画と音声。"""
    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.util import Inches
    from lxml import etree

    prs = Presentation()
    # 1枚目: フェードで入る。図形の並びとクリックの順を変えてある。
    s = prs.slides.add_slide(prs.slide_layouts[6])
    shapes = []
    for i, (label, rgb) in enumerate(
        [("フェード", (0x2F, 0x6F, 0xBF)), ("スライドイン", (0xC0, 0x50, 0x4D)), ("ズーム", (0x9B, 0xBB, 0x59)), ("ホイール", (0x80, 0x64, 0xA2))]
    ):
        sh = s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Inches(0.5 + 2.3 * i), Inches(3), Inches(2), Inches(1.2))
        sh.fill.solid()
        sh.fill.fore_color.rgb = RGBColor(*rgb)
        sh.text_frame.text = label
        shapes.append(sh.shape_id)
    title = s.shapes.add_textbox(Inches(0.5), Inches(1), Inches(9), Inches(1))
    title.text_frame.text = "クリックで順に出る"
    fade, fly, zoom, wheel = shapes
    clicks = [
        # クリック1: フェード、同時にスライドイン（左から）、その後にズーム
        _group(10, 0, _effect(11, 10, "entr", 0, "clickEffect", fade, 500) + _effect(14, 2, "entr", 8, "withEffect", fly, 500))
        + _group(17, 500, _effect(18, 53, "entr", 16, "afterEffect", zoom, 500)),
        # クリック2: ホイール（再生しない種類。そのステップで表示だけ）
        _group(21, 0, _effect(22, 21, "entr", 1, "clickEffect", wheel, 1000)),
        # クリック3: 強調（スピン）。見た目は変えない
        _group(25, 0, _effect(26, 8, "emph", 0, "clickEffect", fade, 2000)),
    ]
    clicks = "".join(
        f"""<p:par><p:cTn id="{100 + i}" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst>
<p:childTnLst>{c}</p:childTnLst></p:cTn></p:par>"""
        for i, c in enumerate(clicks)
    )
    s._element.append(
        etree.fromstring(
            f"""<p:timing xmlns:p="{P}"><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>
<p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{clicks}</p:childTnLst></p:cTn>
<p:prevCondLst><p:cond evt="onPrev" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>
<p:nextCondLst><p:cond evt="onNext" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>
</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"""
        )
    )
    _set_transition(
        s,
        f"""<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">
<mc:Choice Requires="p14"><p:transition xmlns:p="{P}" spd="slow" p14:dur="1000"><p:fade/></p:transition></mc:Choice>
<mc:Fallback><p:transition xmlns:p="{P}" spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>""",
    )
    # 2枚目: プッシュ（上へ）
    s = prs.slides.add_slide(prs.slide_layouts[6])
    s.shapes.add_textbox(Inches(1), Inches(3), Inches(8), Inches(1)).text_frame.text = "プッシュで入る"
    _set_transition(s, f"""<p:transition xmlns:p="{P}" spd="med"><p:push dir="u"/></p:transition>""")
    # 3枚目: ワイプ。動画（中身は形だけ）は最初の1コマ（ポスター画像）を表示する
    s = prs.slides.add_slide(prs.slide_layouts[6])
    s.shapes.add_textbox(Inches(1), Inches(0.5), Inches(8), Inches(1)).text_frame.text = "ワイプで入る・動画"
    s.shapes.add_movie(
        io.BytesIO(b"\x00\x00\x00\x18ftypmp42forma-dummy-video"),
        Inches(2),
        Inches(2),
        Inches(4),
        Inches(3),
        poster_frame_image=io.BytesIO(png(64, 48, (0x30, 0x30, 0x90))),
        mime_type="video/mp4",
    )
    _add_audio(s, png(32, 32, (0x90, 0x30, 0x30)))
    _set_transition(s, f"""<p:transition xmlns:p="{P}"><p:wipe dir="r"/></p:transition>""")
    prs.save(OUT / "animation.pptx")

A_NS = "http://schemas.openxmlformats.org/drawingml/2006/main"
P14 = "http://schemas.microsoft.com/office/powerpoint/2010/main"
P15 = "http://schemas.microsoft.com/office/powerpoint/2012/main"
MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"


def _tgt(spid):
    return f'<p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl>'


def _bh(cid, spid, dur):
    return f'<p:cBhvr><p:cTn id="{cid}" dur="{dur}" fill="hold"/>{_tgt(spid)}</p:cBhvr>'


def _eff2(cid, cls, node, spid, kind):
    """動作の要素ごとの効果1つ。presetID・presetSubtype・attrName など値が未確認のものは書かない（API-NOTES 2.6・2.8）。"""
    b = {
        "set": f'<p:set><p:cBhvr><p:cTn id="{cid + 1}" dur="1" fill="hold"/>{_tgt(spid)}</p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set>',
        "scale": f'<p:animScale>{_bh(cid + 1, spid, 500)}<p:by x="150000" y="150000"/></p:animScale>',
        "rot": f'<p:animRot by="5400000">{_bh(cid + 1, spid, 500)}</p:animRot>',
        "clr": f'<p:animClr clrSpc="rgb" dir="cw">{_bh(cid + 1, spid, 500)}<p:to><a:srgbClr xmlns:a="{A_NS}" val="FF0000"/></p:to></p:animClr>',
        "motion": f'<p:animMotion path="M 0 0 L 0.25 0 E">{_bh(cid + 1, spid, 500)}</p:animMotion>',
        "effect": f'<p:animEffect transition="{"out" if cls == "exit" else "in"}" filter="blinds(horizontal)">{_bh(cid + 1, spid, 500)}</p:animEffect>',
    }[kind]
    return f'<p:par><p:cTn id="{cid}" presetClass="{cls}" fill="hold" nodeType="{node}"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>{b}</p:childTnLst></p:cTn></p:par>'


def _timing(main, extra=""):
    """p:timing 全体。main = 主シーケンスの中身、extra = 同じ階層に足す p:seq（interactiveSeq など）。"""
    return f"""<p:timing xmlns:p="{P}"><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>
<p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{main}</p:childTnLst></p:cTn>
<p:prevCondLst><p:cond evt="onPrev" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>
<p:nextCondLst><p:cond evt="onNext" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>{extra}
</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"""


def _boxes(slide, labels):
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.util import Inches
    ids = []
    for i, label in enumerate(labels):
        sh = slide.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Inches(0.3 + 1.6 * (i % 6)), Inches(1 + 1.6 * (i // 6)), Inches(1.4), Inches(1))
        sh.text_frame.text = label
        ids.append(sh.shape_id)
    return ids


def animation_effects():
    """動作の要素（set / animScale / animRot / animClr / animMotion / animEffect）× presetClass（entr / exit / emph / path）。"""
    from pptx import Presentation
    from lxml import etree

    prs = Presentation()
    for cls, kinds in [
        ("entr", ["set", "effect", "scale", "rot", "clr"]),
        ("exit", ["set", "effect", "scale", "rot", "clr"]),
        ("emph", ["scale", "rot", "clr", "set"]),
        ("path", ["motion"]),
    ]:
        s = prs.slides.add_slide(prs.slide_layouts[6])
        ids = _boxes(s, kinds)
        main = "".join(_group(10 + 10 * i, "indefinite", _eff2(11 + 10 * i, cls, "clickEffect", spid, k)) for i, (spid, k) in enumerate(zip(ids, kinds)))
        s._element.append(etree.fromstring(_timing(main)))
    prs.save(OUT / "animation_effects.pptx")


def animation_triggers():
    """開始のきっかけ: clickEffect / withEffect / afterEffect、図形のクリックで始まる interactiveSeq。"""
    from pptx import Presentation
    from lxml import etree

    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[6])
    a, b, c, btn, tgt = _boxes(s, ["クリック", "同時", "その後", "ボタン", "対象"])
    click = _group(10, "indefinite", _group(11, 0, _eff2(12, "entr", "clickEffect", a, "set") + _eff2(20, "entr", "withEffect", b, "set")) + _group(30, 500, _eff2(31, "entr", "afterEffect", c, "set")))
    inter = f"""<p:seq concurrent="1" nextAc="seek"><p:cTn id="50" restart="whenNotActive" nodeType="interactiveSeq"><p:stCondLst><p:cond evt="onClick" delay="0"><p:tgtEl><p:spTgt spid="{btn}"/></p:tgtEl></p:cond></p:stCondLst>
<p:childTnLst>{_group(51, 0, _eff2(52, "emph", "clickEffect", tgt, "scale"))}</p:childTnLst></p:cTn></p:seq>"""
    s._element.append(etree.fromstring(_timing(click, inter)))
    prs.save(OUT / "animation_triggers.pptx")


def _trans_deck(name, bodies):
    from pptx import Presentation
    from pptx.util import Inches
    prs = Presentation()
    for label, body in bodies:
        s = prs.slides.add_slide(prs.slide_layouts[6])
        s.shapes.add_textbox(Inches(1), Inches(3), Inches(8), Inches(1)).text_frame.text = label
        _set_transition(s, body)
    prs.save(OUT / f"{name}.pptx")


def transitions():
    """画面切り替え: cover の 8 方向（U23）と、属性なしの最小の形（要素名だけ。値が未確認のため）。"""
    cover = [(f"cover {d}", f'<p:transition xmlns:p="{P}"><p:cover dir="{d}"/></p:transition>') for d in ["d", "l", "r", "u", "ld", "lu", "rd", "ru"]]
    _trans_deck("transitions_cover", cover)
    p_only = "blinds checker circle dissolve comb cut diamond newsflash plus pull random randomBar split strips wedge wheel zoom".split()
    p14 = "flash vortex switch flip ripple glitter honeycomb prism doors window shred ferris flythrough warp gallery conveyor pan reveal wheelReverse".split()
    bodies = [(n, f'<p:transition xmlns:p="{P}"><p:{n}/></p:transition>') for n in p_only]
    bodies += [
        (
            "p14 " + n,
            f'<mc:AlternateContent xmlns:mc="{MC}" xmlns:p14="{P14}"><mc:Choice Requires="p14"><p:transition xmlns:p="{P}"><p14:{n}/></p:transition></mc:Choice>'
            f'<mc:Fallback><p:transition xmlns:p="{P}"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>',
        )
        for n in p14
    ]
    bodies.append(("p15 prstTrans", f'<p:transition xmlns:p="{P}" xmlns:p15="{P15}"><p15:prstTrans prst="pageCurlDouble"/></p:transition>'))
    _trans_deck("transitions_min", bodies)


def _add_audio(slide, poster):
    """音声（中身は形だけ）。python-pptx に音声の追加は無いので、動画として足して a:audioFile と関係の種類を直す。"""
    from pptx.util import Inches
    import tempfile

    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "sound.mp3"
        path.write_bytes(b"ID3\x03\x00\x00\x00\x00\x00\x00forma-dummy-audio")
        pic = slide.shapes.add_movie(
            str(path), Inches(7), Inches(2), Inches(1), Inches(1), poster_frame_image=io.BytesIO(poster), mime_type="audio/mpeg"
        )
    A = "http://schemas.openxmlformats.org/drawingml/2006/main"
    vf = pic._element.find(f".//{{{A}}}videoFile")
    vf.tag = f"{{{A}}}audioFile"
    rid = vf.get("{http://schemas.openxmlformats.org/officeDocument/2006/relationships}link")
    rel = slide.part.rels[rid]
    rel._reltype = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/audio"
    rel.__dict__.pop("reltype", None)  # lazyproperty に古い値が入っていれば捨てる
    # 発表の手順の再生ノードも音声にする（p:video → p:audio）
    for v in slide._element.iter(f"{{{P}}}video"):
        if any(t.get("spid") == str(pic.shape_id) for t in v.iter(f"{{{P}}}spTgt")):
            v.tag = f"{{{P}}}audio"


def notes():
    """ノート（M7-T02）: ノートのあるスライド2枚・無いスライド1枚。1枚目のノートには理解しない拡張を入れる。"""
    from pptx import Presentation
    from lxml import etree

    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[1])
    s.shapes.title.text = "ノートのあるスライド"
    tf = s.notes_slide.notes_text_frame
    tf.text = "話すこと: はじめに"
    r = tf.add_paragraph().add_run()
    r.text = "太字の注意"
    r.font.bold = True
    ext = etree.fromstring(
        f'<p:extLst xmlns:p="{P}"><p:ext uri="{{F0F0F0F0-0000-4000-8000-000000000001}}">'
        '<forma:keep xmlns:forma="urn:forma-test" v="1"/></p:ext></p:extLst>'
    )
    s.notes_slide._element.append(ext)
    s = prs.slides.add_slide(prs.slide_layouts[5])
    s.shapes.title.text = "ノートの無いスライド"
    s = prs.slides.add_slide(prs.slide_layouts[5])
    s.shapes.title.text = "3枚目"
    s.notes_slide.notes_text_frame.text = "3枚目のノート"
    prs.save(OUT / "notes.pptx")


P188 = "http://schemas.microsoft.com/office/powerpoint/2018/8/main"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def _cm_body(text):
    return f'<p188:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="ja-JP"/><a:t>{text}</a:t></a:r></a:p></p188:txBody>'


P14 = "http://schemas.microsoft.com/office/powerpoint/2010/main"
PC = "http://schemas.microsoft.com/office/powerpoint/2013/main/command"
AC = "http://schemas.microsoft.com/office/drawing/2013/main/command"
SHAPE_CID = "{A0000000-0000-4000-8000-000000000001}"


# 以下は PowerPoint の実物の形（docs/vendor/ooxml-comments 7章）。値はすべて架空。
def _el(xml):
    from lxml import etree

    return etree.fromstring(xml)


def _creation_id(slide):
    return 0x1A2B3C00 + slide.slide_id


def _sld_mks(slide):
    return f'<pc:docMk xmlns:pc="{PC}"/><pc:sldMk xmlns:pc="{PC}" cId="{_creation_id(slide)}" sldId="{slide.slide_id}"/>'


def _on_slide(slide):
    return f'<pc:sldMkLst xmlns:pc="{PC}">{_sld_mks(slide)}</pc:sldMkLst>'


def _on_title(slide):
    shape = slide.shapes.title
    shape._element.nvSpPr.cNvPr.append(_el(
        f'<a:extLst xmlns:a="{A}"><a:ext uri="{{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}}">'
        f'<a16:creationId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" id="{SHAPE_CID}"/></a:ext></a:extLst>'
    ))
    return (f'<ac:deMkLst xmlns:ac="{AC}">{_sld_mks(slide)}'
            f'<ac:spMk id="{shape.shape_id}" creationId="{SHAPE_CID}"/></ac:deMkLst>')


def _add_comment_part(slide, xml):
    from pptx.opc.package import Part
    from pptx.opc.packuri import PackURI

    cid = _creation_id(slide)
    name = f"/ppt/comments/modernComment_{slide.slide_id:X}_{cid:08X}.xml"
    part = Part(PackURI(name), "application/vnd.ms-powerpoint.comments+xml", slide.part.package, xml.encode())
    rid = slide.part.relate_to(part, "http://schemas.microsoft.com/office/2018/10/relationships/comments")
    slide._element.cSld.append(_el(
        f'<p:extLst xmlns:p="{P}"><p:ext uri="{{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}}">'
        f'<p14:creationId xmlns:p14="{P14}" val="{cid}"/></p:ext></p:extLst>'
    ))
    slide._element.append(_el(
        f'<p:extLst xmlns:p="{P}"><p:ext uri="{{6950BFC3-D8DA-4A85-94F7-54DA5524770B}}">'
        f'<p188:commentRel xmlns:p188="{P188}" xmlns:r="{R}" r:id="{rid}"/></p:ext></p:extLst>'
    ))


def comments():
    """新しい形式のコメント（M8-T02a）。python-pptx は書けないので XML を手で組み立てる。
    1枚目: タイトルに付けた返信つき・理解しない拡張つきの解決済み（resolved）と、スライドに付けた未解決の1件。
    2枚目: closed。実物は pos を書かないが、読めることを確かめる変種としてここだけ pos を持つ。3枚目: なし。"""
    from pptx import Presentation
    from pptx.opc.package import Part
    from pptx.opc.packuri import PackURI

    prs = Presentation()
    slides = []
    for title in ["コメントのあるスライド", "閉じたコメント", "コメントなし"]:
        s = prs.slides.add_slide(prs.slide_layouts[5])
        s.shapes.title.text = title
        slides.append(s)
    pkg = prs.part.package
    head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    ns = f'xmlns:a="{A}" xmlns:r="{R}" xmlns:p188="{P188}"'
    ya, bo = "{00000000-0000-4000-8000-0000000000A1}", "{00000000-0000-4000-8000-0000000000B2}"
    authors = (
        f"{head}<p188:authorLst {ns}>"
        f'<p188:author id="{ya}" name="山田 花子" initials="YH" userId="yamada" providerId="None"/>'
        f'<p188:author id="{bo}" name="Bob" initials="B" userId="bob" providerId="None"/>'
        "</p188:authorLst>"
    )
    prs.part.relate_to(
        Part(PackURI("/ppt/authors.xml"), "application/vnd.ms-powerpoint.authors+xml", pkg, authors.encode()),
        "http://schemas.microsoft.com/office/2018/10/relationships/authors",
    )
    lists = [
        f'<p188:cm id="{{C0000000-0000-4000-8000-000000000001}}" authorId="{ya}" status="resolved" complete="100000" created="2026-11-20T10:00:00.000">'
        f'{_on_title(slides[0])}'
        f'<p188:replyLst><p188:reply id="{{D0000000-0000-4000-8000-000000000001}}" authorId="{bo}" created="2026-11-20T11:00:00.000">'
        f'{_cm_body("了解です")}</p188:reply></p188:replyLst>'
        f'{_cm_body("ここを直す")}'
        '<p188:extLst><p188:ext uri="{F0F0F0F0-0000-4000-8000-000000000002}"><forma:keep xmlns:forma="urn:forma-test" v="1"/></p188:ext></p188:extLst>'
        "</p188:cm>"
        f'<p188:cm id="{{C0000000-0000-4000-8000-000000000002}}" authorId="{bo}" created="2026-11-21T09:30:00.000">{_on_slide(slides[0])}{_cm_body("二つ目")}</p188:cm>',
        f'<p188:cm id="{{C0000000-0000-4000-8000-000000000003}}" authorId="{ya}" status="closed" created="2026-11-21T12:00:00.000">{_on_slide(slides[1])}<p188:pos x="1000000" y="500000"/>{_cm_body("閉じた")}</p188:cm>',
    ]
    for slide, cms in zip(slides, lists):
        _add_comment_part(slide, f"{head}<p188:cmLst {ns}>{cms}</p188:cmLst>")
    prs.save(OUT / "comments.pptx")


def comments_legacy():
    """従来の形式のコメント（SL-M8-1）。comments.pptx（新形式）とは別。
    comments_legacy.pptx: 1枚目に従来形式2件（作者2人）、2枚目に1件、3枚目なし。
    comments_mixed.pptx: 同じ内容に加え、1枚目に新形式1件も並ぶ。
    p:pos の単位は出典に無い（ooxml-comments 2章）ので、小さい値を仮に置く。"""
    from pptx import Presentation
    from pptx.opc.package import Part
    from pptx.opc.packuri import PackURI

    head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    pns = f'xmlns:a="{A}" xmlns:r="{R}" xmlns:p="{P}"'
    for name, mixed in [("comments_legacy", False), ("comments_mixed", True)]:
        prs = Presentation()
        slides = []
        for title in ["従来のコメント", "従来のコメント2", "コメントなし"]:
            s = prs.slides.add_slide(prs.slide_layouts[5])
            s.shapes.title.text = title
            slides.append(s)
        pkg = prs.part.package
        authors = (
            f"{head}<p:cmAuthorLst {pns}>"
            '<p:cmAuthor id="0" name="山田 花子" initials="YH" lastIdx="2" clrIdx="0"/>'
            '<p:cmAuthor id="1" name="Bob" initials="B" lastIdx="1" clrIdx="1"/>'
            "</p:cmAuthorLst>"
        )
        prs.part.relate_to(
            Part(PackURI("/ppt/commentAuthors.xml"), "application/vnd.openxmlformats-officedocument.presentationml.commentAuthors+xml", pkg, authors.encode()),
            f"{R}/commentAuthors",
        )

        def cm(author, idx, dt, x, y, text):
            return f'<p:cm authorId="{author}" dt="{dt}" idx="{idx}"><p:pos x="{x}" y="{y}"/><p:text>{text}</p:text></p:cm>'

        lists = [
            cm(0, 1, "2026-11-20T10:00:00.000", 10, 10, "ここを直す") + cm(1, 1, "2026-11-20T11:00:00.000", 200, 150, "了解です"),
            cm(0, 2, "2026-11-21T09:30:00.000", 50, 80, "二枚目のコメント"),
        ]
        for n, (slide, cms) in enumerate(zip(slides, lists), 1):
            xml = f"{head}<p:cmLst {pns}>{cms}</p:cmLst>"
            part = Part(PackURI(f"/ppt/comments/comment{n}.xml"), "application/vnd.openxmlformats-officedocument.presentationml.comments+xml", pkg, xml.encode())
            slide.part.relate_to(part, f"{R}/comments")
        if mixed:
            ya = "{00000000-0000-4000-8000-0000000000A1}"
            nauth = (
                f'{head}<p188:authorLst xmlns:p188="{P188}">'
                f'<p188:author id="{ya}" name="山田 花子" initials="YH" userId="yamada" providerId="None"/></p188:authorLst>'
            )
            prs.part.relate_to(
                Part(PackURI("/ppt/authors.xml"), "application/vnd.ms-powerpoint.authors+xml", pkg, nauth.encode()),
                "http://schemas.microsoft.com/office/2018/10/relationships/authors",
            )
            xml = (
                f'{head}<p188:cmLst xmlns:a="{A}" xmlns:p188="{P188}">'
                f'<p188:cm id="{{C0000000-0000-4000-8000-000000000010}}" authorId="{ya}" created="2026-11-22T08:00:00.000">{_on_slide(slides[0])}{_cm_body("新形式のコメント")}</p188:cm></p188:cmLst>'
            )
            _add_comment_part(slides[0], xml)
        prs.save(OUT / f"{name}.pptx")


def _media_deck():
    from pptx import Presentation
    from pptx.util import Inches
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[6])
    s.shapes.add_textbox(Inches(1), Inches(0.5), Inches(8), Inches(1)).text_frame.text = "動画のスライド"
    return prs, s


def media_embedded():
    """動画（mp4 のダミー）とポスター、音声（mp3 のダミー）。別の図形（テキスト）を編集しても残ることの確認用。"""
    from pptx.util import Inches
    prs, s = _media_deck()
    s.shapes.add_movie(
        io.BytesIO(b"\x00\x00\x00\x18ftypmp42forma-dummy-video"),
        Inches(2), Inches(2), Inches(4), Inches(3),
        poster_frame_image=io.BytesIO(png(64, 48, (0x30, 0x30, 0x90))), mime_type="video/mp4",
    )
    _add_audio(s, png(32, 32, (0x90, 0x30, 0x30)))
    prs.save(OUT / "media_embedded.pptx")


def media_external():
    """外部（TargetMode="External"）の動画。ポスターは埋め込み。"""
    from pptx.util import Inches
    prs, s = _media_deck()
    pic = s.shapes.add_movie(
        io.BytesIO(b"\x00\x00\x00\x18ftypmp42forma-dummy-video"),
        Inches(2), Inches(2), Inches(4), Inches(3),
        poster_frame_image=io.BytesIO(png(64, 48, (0x30, 0x90, 0x30))), mime_type="video/mp4",
    )
    P14 = "http://schemas.microsoft.com/office/powerpoint/2010/main"
    vf = pic._element.find(f".//{{{A_NS}}}videoFile")
    old = vf.get(f"{{{R}}}link")
    new = s.part.rels.get_or_add_ext_rel(R + "/video", "http://example.invalid/never-fetched.mp4")
    vf.set(f"{{{R}}}link", new)
    for m in list(pic._element.iter(f"{{{P14}}}media")):
        ext = m.getparent()
        ext.getparent().remove(ext)  # p14:media の入った p:ext ごと外す
    s.part.rels.pop(old)
    prs.save(OUT / "media_external.pptx")


def calc_basic():
    """Sheets 用: 四則・SUM・IF・VLOOKUP・日付の数式を持つ .xlsx。`<v>` は手で書いた Excel 相当の保存値（openpyxl は使わず zipfile で組む）。"""
    import zipfile

    def n(ref, v):
        return f'<c r="{ref}"><v>{v}</v></c>'

    def s(ref, i):
        return f'<c r="{ref}" t="s"><v>{i}</v></c>'

    def f(ref, formula, v, t=None):
        ta = f' t="{t}"' if t else ""
        return f'<c r="{ref}"{ta}><f>{formula}</f><v>{v}</v></c>'

    rows = [
        [n("A1", 10), n("B1", 3)],
        [f("A2", "A1+B1", 13), f("B2", "A1-B1", 7), f("C2", "A1*B1", 30), f("D2", "A1/B1", 3.3333333333333335), f("E2", "1/0", "#DIV/0!", "e")],
        [f("A3", "SUM(A1:B1)", 13), f("B3", 'IF(A1&gt;B1,"big","small")', "big", "str")],
        [],
        [n("A5", 1), s("B5", 0)],
        [n("A6", 2), s("B6", 1)],
        [n("A7", 3), s("B7", 2)],
        [f("A8", "VLOOKUP(2,A5:B7,2,FALSE)", "two", "str")],
        [f("A9", "DATE(2024,3,15)", 45366), f("B9", "A9+30", 45396), f("C9", "YEAR(A9)", 2024), f("D9", "A1&gt;B1", 1, "b")],
    ]
    sheet_data = "".join(f'<row r="{i + 1}">{"".join(r)}</row>' for i, r in enumerate(rows) if r)
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId3" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="3" uniqueCount="3"><si><t>one</t></si><si><t>two</t></si><si><t>three</t></si></sst>',
        "xl/worksheets/sheet1.xml": f'{hdr}<worksheet {ns}><sheetData>{sheet_data}</sheetData></worksheet>',
    }
    with zipfile.ZipFile(OUT / "calc_basic.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def preserve_parts():
    """Sheets 用: IronCalc が保持しない部品（グラフ・入力規則・条件付き書式・定義名・VBA のダミー）を持つ 2 シートの .xlsx。往復保存テスト用（zipfile で手組み）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    sheet1 = (
        f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetData>'
        '<row r="1"><c r="A1"><v>10</v></c><c r="B1" t="s"><v>0</v></c></row>'
        '<row r="2"><c r="A2"><f>A1*2</f><v>20</v></c></row>'
        '</sheetData>'
        '<conditionalFormatting sqref="A1:A2"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>15</formula></cfRule></conditionalFormatting>'
        '<dataValidations count="1"><dataValidation type="whole" operator="between" allowBlank="1" showErrorMessage="1" sqref="A1"><formula1>0</formula1><formula2>100</formula2></dataValidation></dataValidations>'
        '<drawing r:id="rId1"/></worksheet>'
    )
    sheet2 = f'{hdr}<worksheet {ns}><sheetData><row r="1"><c r="A1"><v>7</v></c></row></sheetData></worksheet>'
    c = "application/vnd.openxmlformats-officedocument.drawingml"
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="{c}.chartshapes+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="{c}.chart+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="Limit">Data!$A$1</definedName></definedNames></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId4" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId5" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>',
        "xl/worksheets/_rels/sheet1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing1.xml"/></Relationships>',
        "xl/drawings/drawing1.xml": f'{hdr}<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>',
        "xl/drawings/_rels/drawing1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/chart" Target="../charts/chart1.xml"/></Relationships>',
        "xl/charts/chart1.xml": f'{hdr}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:ser><c:val><c:numRef><c:f>Data!$A$1:$A$2</c:f></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>',
        "xl/vbaProject.bin": b"\xd0\xcf\x11\xe0forma-dummy-vba",
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="1" uniqueCount="1"><si><t>label</t></si></sst>',
        "xl/worksheets/sheet1.xml": sheet1,
        "xl/worksheets/sheet2.xml": sheet2,
    }
    with zipfile.ZipFile(OUT / "preserve_parts.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def style_basic():
    """Sheets 用: 書式（太字・斜体・下線・色・背景・罫線・中央寄せ・折り返し・結合・列幅・行高）の見本（zipfile で手組み）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    sheet = (
        f'{hdr}<worksheet {ns}><cols><col min="2" max="3" width="20.7109375" customWidth="1"/></cols><sheetData>'
        '<row r="1"><c r="A1" s="1" t="inlineStr"><is><t>bold</t></is></c><c r="B1" s="2" t="inlineStr"><is><t>it</t></is></c><c r="C1" s="3"><v>5</v></c><c r="D1" s="4" t="inlineStr"><is><t>wrap me</t></is></c></row>'
        '<row r="2" ht="30" customHeight="1"><c r="A2"><v>1</v></c></row>'
        '<row r="3"><c r="A3"><v>9</v></c></row>'
        '</sheetData><mergeCells count="1"><mergeCell ref="A3:B4"/></mergeCells></worksheet>'
    )
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": (
            f'{hdr}<styleSheet {ns}><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font>'
            '<font><b/><sz val="11"/><name val="Calibri"/></font>'
            '<font><i/><u/><sz val="14"/><color rgb="FFFF0000"/><name val="Calibri"/></font></fonts>'
            '<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>'
            '<fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/><bgColor indexed="64"/></patternFill></fill></fills>'
            '<borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border>'
            '<border><left style="thin"><color rgb="FF000000"/></left><right style="medium"><color rgb="FF0000FF"/></right><top style="thick"><color rgb="FFFF0000"/></top><bottom/><diagonal/></border></borders>'
            '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
            '<cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>'
            '<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>'
            '<xf numFmtId="0" fontId="2" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/>'
            '<xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/>'
            '<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment horizontal="center" wrapText="1"/></xf></cellXfs>'
            '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>'
        ),
        "xl/worksheets/sheet1.xml": sheet,
    }
    with zipfile.ZipFile(OUT / "style_basic.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def style_fonts():
    """Sheets 用: フォント名の見本。style_basic を元に A1=MS Gothic・B1=Yu Mincho・他は Calibri にする。"""
    import zipfile

    style_basic()
    with zipfile.ZipFile(OUT / "style_basic.xlsx") as zi:
        parts = {n: zi.read(n) for n in zi.namelist()}
    x = parts["xl/styles.xml"].decode()
    x = x.replace('<b/><sz val="11"/><name val="Calibri"/>', '<b/><sz val="11"/><name val="MS Gothic"/>')
    x = x.replace('<color rgb="FFFF0000"/><name val="Calibri"/>', '<color rgb="FFFF0000"/><name val="Yu Mincho"/>')
    parts["xl/styles.xml"] = x.encode()
    with zipfile.ZipFile(OUT / "style_fonts.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def style_halfpt():
    """Sheets 用: IronCalc が読み落とす書式の見本（SH-M5-1d）。style_basic を元に、A1 の文字を 10.5pt・charset 付き・
    保護なし（protection）にし、C1 の罫線の左を破線（IronCalc は thin に読む）にする。"""
    import zipfile

    style_basic()
    with zipfile.ZipFile(OUT / "style_basic.xlsx") as zi:
        parts = {n: zi.read(n) for n in zi.namelist()}
    x = parts["xl/styles.xml"].decode()
    x = x.replace('<font><b/><sz val="11"/><name val="Calibri"/></font>', '<font><b/><sz val="10.5"/><name val="Calibri"/><charset val="128"/></font>')
    x = x.replace('<left style="thin"><color rgb="FF000000"/></left>', '<left style="dashed"><color rgb="FF000000"/></left>')
    x = x.replace('xfId="0" applyFont="1"/>', 'xfId="0" applyFont="1" applyProtection="1"><protection locked="0"/></xf>', 1)
    parts["xl/styles.xml"] = x.encode()
    with zipfile.ZipFile(OUT / "style_halfpt.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def _cond_book(name, rules):
    """Sheets 用: 条件付き書式の見本（SH-M2-6a。zipfile で手組み）。A: 5,10,11,20 / B: 1,2,3 / C: 10,20,40 / D: 1,2,3 / E1: 背景だけ（値なし）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    a, b, c, d = [5, 10, 11, 20], [1, 2, 3], [10, 20, 40], [1, 2, 3]
    rows = ""
    for i in range(4):
        cells = f'<c r="A{i+1}"><v>{a[i]}</v></c>'
        if i < 3:
            cells += f'<c r="B{i+1}"><v>{b[i]}</v></c><c r="C{i+1}"><v>{c[i]}</v></c><c r="D{i+1}"><v>{d[i]}</v></c>'
        if i == 0:
            cells += '<c r="E1" s="1"/>'
        rows += f'<row r="{i+1}">{cells}</row>'
    sheet = f'{hdr}<worksheet {ns}><sheetData>{rows}</sheetData>{rules}</worksheet>'
    styles = f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="2" borderId="0" xfId="0" applyFill="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="2"><dxf><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/><bgColor rgb="FFFF0000"/></patternFill></fill></dxf><dxf><font><b/><color rgb="FF0000FF"/></font></dxf></dxfs></styleSheet>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": styles,
        "xl/worksheets/sheet1.xml": sheet,
    }
    with zipfile.ZipFile(OUT / name, "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def cond_basic():
    _cond_book("cond_basic.xlsx", (
        '<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>10</formula></cfRule></conditionalFormatting>'
        '<conditionalFormatting sqref="B1:B3"><cfRule type="colorScale" priority="2"><colorScale><cfvo type="min"/><cfvo type="max"/><color rgb="FFFFFFFF"/><color rgb="FFFF0000"/></colorScale></cfRule></conditionalFormatting>'
        '<conditionalFormatting sqref="C1:C3"><cfRule type="dataBar" priority="3"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting>'
        '<conditionalFormatting sqref="D1:D3"><cfRule type="expression" dxfId="1" priority="4"><formula>D1&gt;1</formula></cfRule></conditionalFormatting>'
    ))


def cond_unread():
    _cond_book("cond_unread.xlsx", (
        '<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>10</formula></cfRule></conditionalFormatting>'
        '<conditionalFormatting sqref="B1:B3"><cfRule type="futureKind" priority="2"/></conditionalFormatting>'
    ))


def cond_x14():
    """Sheets 用: 拡張の形（x14）の条件付き書式の見本（SH-M5-1e3）。A: セルの値（priority 2）/ B: 読めない種類（priority 1）/
    C: x14 の id でつながったデータバー（priority 4）/ D: extLst だけの数式（別シート参照の形。x14:dxf つき、priority 3）/
    E: IronCalc が x14 で読まない別シート参照の cellIs（priority 5）。"""
    x14 = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
    xm = "http://schemas.microsoft.com/office/excel/2006/main"
    _cond_book("cond_x14.xlsx", (
        '<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="2" operator="greaterThan"><formula>10</formula></cfRule></conditionalFormatting>'
        '<conditionalFormatting sqref="B1:B3"><cfRule type="futureKind" priority="1"/></conditionalFormatting>'
        '<conditionalFormatting sqref="C1:C3"><cfRule type="dataBar" priority="4"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar>'
        f'<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="{x14}"><x14:id>{{00000001-0000-4000-8000-000000000001}}</x14:id></ext></extLst></cfRule></conditionalFormatting>'
        f'<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="{x14}"><x14:conditionalFormattings>'
        f'<x14:conditionalFormatting xmlns:xm="{xm}"><x14:cfRule type="dataBar" id="{{00000001-0000-4000-8000-000000000001}}"><x14:dataBar minLength="0" maxLength="100" gradient="0"><x14:cfvo type="autoMin"/><x14:cfvo type="autoMax"/><x14:negativeFillColor rgb="FF00B050"/><x14:axisColor rgb="FF000000"/></x14:dataBar></x14:cfRule><xm:sqref>C1:C3</xm:sqref></x14:conditionalFormatting>'
        f'<x14:conditionalFormatting xmlns:xm="{xm}"><x14:cfRule type="expression" priority="3" id="{{00000002-0000-4000-8000-000000000002}}"><xm:f>Sheet1!$A$1&gt;0</xm:f><x14:dxf><fill><patternFill patternType="solid"><bgColor rgb="FF00FF00"/></patternFill></fill></x14:dxf></x14:cfRule><xm:sqref>D1:D3</xm:sqref></x14:conditionalFormatting>'
        f'<x14:conditionalFormatting xmlns:xm="{xm}"><x14:cfRule type="cellIs" priority="5" operator="equal" id="{{00000003-0000-4000-8000-000000000003}}"><xm:f>Sheet1!$A$1</xm:f><x14:dxf><font><b/></font></x14:dxf></x14:cfRule><xm:sqref>E1:E3</xm:sqref></x14:conditionalFormatting>'
        '</x14:conditionalFormattings></ext></extLst>'
    ))


def validation():
    """Sheets 用: 入力規則の見本（SH-M3-10a。_cond_book の値に規則だけ足す。x14 のリストと読めない種類も1つずつ。SH-M5-1e2 で imeMode と xWindow を足した）。"""
    x14 = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
    xm = "http://schemas.microsoft.com/office/excel/2006/main"
    _cond_book("validation.xlsx", (
        '<dataValidations xWindow="10" count="9">'
        '<dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" promptTitle="選ぶ" prompt="一覧から選びます" sqref="F1:F5"><formula1>"Yes,No,Maybe"</formula1></dataValidation>'
        '<dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="G1:G3"><formula1>$A$1:$A$4</formula1></dataValidation>'
        '<dataValidation type="whole" errorStyle="warning" imeMode="hiragana" allowBlank="1" showErrorMessage="1" errorTitle="範囲外" error="1〜10 の整数" sqref="H1:H5"><formula1>1</formula1><formula2>10</formula2></dataValidation>'
        '<dataValidation type="decimal" operator="greaterThan" errorStyle="information" showErrorMessage="1" sqref="I1"><formula1>$B$1</formula1></dataValidation>'
        '<dataValidation type="textLength" operator="lessThanOrEqual" showErrorMessage="1" sqref="J1:J2 L1"><formula1>3</formula1></dataValidation>'
        '<dataValidation type="custom" showErrorMessage="1" sqref="K1:K5"><formula1>ISEVEN(K1)</formula1></dataValidation>'
        '<dataValidation type="date" showErrorMessage="1" sqref="M1"><formula1>46023</formula1><formula2>46387</formula2></dataValidation>'
        '<dataValidation type="list" showDropDown="1" sqref="N1"><formula1>"a &amp; b,c"</formula1></dataValidation>'
        '<dataValidation type="futureKind" sqref="O1"/>'
        '</dataValidations>'
        f'<extLst><ext uri="{{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}}" xmlns:x14="{x14}"><x14:dataValidations xmlns:xm="{xm}" count="1">'
        '<x14:dataValidation type="list" allowBlank="1" showErrorMessage="1"><x14:formula1><xm:f>Sheet1!$C$1:$C$3</xm:f></x14:formula1><xm:sqref>P1:P2</xm:sqref></x14:dataValidation>'
        '</x14:dataValidations></ext></extLst>'
    ))


def print_setup():
    """Sheets 用: 印刷設定の見本（SH-M2-10b。A3 横・余白・scale 80・fitToPage・Sheet1 の印刷範囲 B2:D10。2 枚目は既定。zipfile で手組み）。"""
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    s1 = (f'{hdr}<worksheet {ns}><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetData><row r="2"><c r="B2"><v>1</v></c></row></sheetData>'
          '<pageMargins left="0.5" right="0.25" top="1" bottom="1.5" header="0.3" footer="0.3"/>'
          '<pageSetup paperSize="8" scale="80" fitToWidth="1" fitToHeight="0" orientation="landscape"/></worksheet>')
    s2 = f'{hdr}<worksheet {ns}><sheetData><row r="1"><c r="A1"><v>2</v></c></row></sheetData></worksheet>'
    _print_book("print_setup.xlsx", s1, s2, '<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$B$2:$D$10</definedName></definedNames>')


def print_breaks():
    """Sheets 用: 手動の改ページと fitToPage の見本（SH-M5-5r2b）。Sheet1 は行 5・10 と列 3 の手動の改ページ
    （行 20 は自動＝man なし）と fitToPage の幅・高さとも 0（自動）。Sheet2 は fitToWidth 2・fitToHeight 3 と
    壊れた brk だけ（id が数でない・0・範囲外）＝改ページなし。"""
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    s1 = (f'{hdr}<worksheet {ns}><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>'
          '<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>'
          '<pageSetup paperSize="9" scale="50" fitToWidth="0" fitToHeight="0" orientation="portrait"/>'
          '<rowBreaks count="3" manualBreakCount="2"><brk id="10" max="16383" man="1"/><brk id="5" max="16383" man="1"/><brk id="20" max="16383"/></rowBreaks>'
          '<colBreaks count="1" manualBreakCount="1"><brk id="3" max="1048575" man="1"/></colBreaks></worksheet>')
    s2 = (f'{hdr}<worksheet {ns}><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetData><row r="1"><c r="A1"><v>2</v></c></row></sheetData>'
          '<pageSetup fitToWidth="2" fitToHeight="3"/>'
          '<rowBreaks count="3" manualBreakCount="3"><brk id="abc" man="1"/><brk id="0" man="1"/><brk id="1048576" man="1"/></rowBreaks></worksheet>')
    _print_book("print_breaks.xlsx", s1, s2, "")


def _print_book(name, s1, s2, defined_names):
    """印刷の見本の 2 シートの本（zipfile で手組み）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Sheet2" sheetId="2" r:id="rId2"/></sheets>{defined_names}</workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/worksheets/sheet1.xml": s1,
        "xl/worksheets/sheet2.xml": s2,
    }
    with zipfile.ZipFile(OUT / name, "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def mini_xls():
    """Sheets 用: 最小の BIFF8 .xls（CFB を手組み）。シート "Data" の A1=42、B1="hi"、A2="=1"（文字）。自作。"""
    import struct

    def rec(t, d):
        return struct.pack("<HH", t, len(d)) + d

    bof = lambda typ: rec(0x0809, struct.pack("<HHHHII", 0x0600, typ, 0x0DBB, 0x07CC, 0, 0x0600))
    def label(r, c, text):
        b = text.encode("latin-1")
        return rec(0x0204, struct.pack("<HHHHB", r, c, 0, len(b), 0) + b)
    sheet = bof(0x10) + rec(0x0203, struct.pack("<HHHd", 0, 0, 0, 42.0)) + label(0, 1, "hi") + label(1, 0, "=1") + rec(0x000A, b"")
    name = b"Data"
    bs_len = 4 + 4 + 2 + 1 + 1 + len(name)
    glob_len = len(bof(5)) + 4 + bs_len + 4
    bs = rec(0x0085, struct.pack("<IBBBB", glob_len, 0, 0, len(name), 0) + name)
    wbs = bof(5) + bs + rec(0x000A, b"") + sheet
    wbs += b"\0" * (4096 - len(wbs))
    n = len(wbs) // 512
    fat = [0xFFFFFFFD, 0xFFFFFFFE] + [i + 3 for i in range(n - 1)] + [0xFFFFFFFE]
    fat += [0xFFFFFFFF] * (128 - len(fat))
    def ent(nm, typ, start, size, child=0xFFFFFFFF):
        u = nm.encode("utf-16-le")
        return u.ljust(64, b"\0") + struct.pack("<HBBIII", len(u) + 2, typ, 1, 0xFFFFFFFF, 0xFFFFFFFF, child) + b"\0" * 36 + struct.pack("<IQ", start, size)

    d = (ent("Root Entry", 5, 0xFFFFFFFE, 0, child=1) + ent("Workbook", 2, 2, len(wbs))).ljust(512, b"\0")
    hdr = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + b"\0" * 16 + struct.pack("<HHHHH", 0x3E, 3, 0xFFFE, 9, 6) + b"\0" * 6
    hdr += struct.pack("<IIIIIIIII", 0, 1, 1, 0, 4096, 0xFFFFFFFE, 0, 0xFFFFFFFE, 0)
    hdr += struct.pack("<I", 0) + b"\xff" * (4 * 108)
    out = hdr + struct.pack("<128I", *fat) + d + wbs
    (OUT / "mini.xls").write_bytes(out)


def rows5000():
    """Sheets 用: 5000 行 x 10 列（数値・文字・SUM/IF の数式）の計測用 .xlsx。`<v>` は計算済みの値（zipfile で手組み）。"""
    import zipfile

    rows = []
    for r in range(1, 5001):
        a, b, c, i = r, r % 97, r * 3 % 101, r % 13
        cells = [
            f'<c r="A{r}"><v>{a}</v></c>', f'<c r="B{r}"><v>{b}</v></c>', f'<c r="C{r}"><v>{c}</v></c>',
            f'<c r="D{r}" t="s"><v>{r % 4}</v></c>', f'<c r="E{r}" t="s"><v>{(r // 4) % 4}</v></c>',
            f'<c r="F{r}"><f>A{r}+B{r}</f><v>{a + b}</v></c>',
            f'<c r="G{r}"><f>SUM(A{r}:C{r})</f><v>{a + b + c}</v></c>',
            f'<c r="H{r}" t="str"><f>IF(A{r}&gt;2500,"hi","lo")</f><v>{"hi" if a > 2500 else "lo"}</v></c>',
            f'<c r="I{r}"><v>{i}</v></c>', f'<c r="J{r}"><f>I{r}*2</f><v>{i * 2}</v></c>',
        ]
        rows.append(f'<row r="{r}">{"".join(cells)}</row>')
    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    sst = "".join(f"<si><t>{w}</t></si>" for w in ["alpha", "beta", "gamma", "delta"])
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId3" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="10000" uniqueCount="4">{sst}</sst>',
        "xl/worksheets/sheet1.xml": f'{hdr}<worksheet {ns}><sheetData>{"".join(rows)}</sheetData></worksheet>',
    }
    with zipfile.ZipFile(OUT / "5000rows.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def calc_special():
    """Sheets 用: 未対応の関数（AGGREGATE）・Web 関数（WEBSERVICE）・外部参照（[1]Sheet1!A1）の保存値つき .xlsx（SH-M2-9。zipfile で手組み）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    rows = (
        '<row r="1"><c r="A1"><v>5</v></c></row>'
        '<row r="2"><c r="A2"><f>AGGREGATE(9,6,A1:A1)</f><v>99</v></c></row>'
        '<row r="3"><c r="A3" t="str"><f>WEBSERVICE("http://example.invalid/x")</f><v>cached</v></c></row>'
        '<row r="4"><c r="A4"><f>[1]Sheet1!$A$1</f><v>42</v></c></row>'
        '<row r="5"><c r="A5"><f>A1*2</f><v>10</v></c></row>'
    )
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="{ct}.externalLink+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rId3"/></externalReferences></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId3" Type="{rel}/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>',
        "xl/externalLinks/externalLink1.xml": f'{hdr}<externalLink {ns}><externalBook xmlns:r="{rel}" r:id="rId1"><sheetNames><sheetName val="Sheet1"/></sheetNames></externalBook></externalLink>',
        "xl/externalLinks/_rels/externalLink1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/externalLinkPath" Target="file:///other.xlsx" TargetMode="External"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/worksheets/sheet1.xml": f'{hdr}<worksheet {ns}><sheetData>{rows}</sheetData></worksheet>',
    }
    with zipfile.ZipFile(OUT / "calc_special.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def freeze_panes():
    """Sheets 用: 枠の固定の見本（SH-M3-9a）。Sheet1 は上2行と左1列を固定、Sheet2 は上3行だけ、Sheet3 は固定でない分割（state="split"）。zipfile で手組み。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'

    def sheet(view, text):
        return (f'{hdr}<worksheet {ns}><sheetViews><sheetView workbookViewId="0">{view}</sheetView></sheetViews>'
                f'<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{text}</t></is></c></row></sheetData></worksheet>')

    views = [
        '<pane xSplit="1" ySplit="2" topLeftCell="B3" activePane="bottomRight" state="frozen"/><selection pane="topRight" activeCell="B1" sqref="B1"/><selection pane="bottomLeft" activeCell="A3" sqref="A3"/><selection pane="bottomRight" activeCell="B3" sqref="B3"/>',
        '<pane ySplit="3" topLeftCell="A4" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A4" sqref="A4"/>',
        '<pane xSplit="2000" ySplit="1500" topLeftCell="C5" activePane="bottomRight" state="split"/>',
    ]
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/>' + "".join(f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="{ct}.worksheet+xml"/>' for i in (1, 2, 3)) + f'<Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets>' + "".join(f'<sheet name="Sheet{i}" sheetId="{i}" r:id="rId{i}"/>' for i in (1, 2, 3)) + '</sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}">' + "".join(f'<Relationship Id="rId{i}" Type="{rel}/worksheet" Target="worksheets/sheet{i}.xml"/>' for i in (1, 2, 3)) + f'<Relationship Id="rId4" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
    }
    for i, v in enumerate(views, 1):
        parts[f"xl/worksheets/sheet{i}.xml"] = sheet(v, f"s{i}")
    with zipfile.ZipFile(OUT / "freeze_panes.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def sheet_charts():
    """Sheets 用: グラフ入りの .xlsx（SH-M4-1。zipfile で手組み）。Data の A2:A4 分類・B2:B4 値（B4 は =B2+B3）・C2:C4 x。
    drawing1 に 棒・折れ線・円・散布図・面・レーダー・組み合わせ・壊れた XML・chartex・関係の無い r:id・画像・3D の棒。
    drawing2（2枚目のシート）に、そのシートの A1 を参照する棒（シートの並べ替えの後も付いて回るかを見る）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    dml = "application/vnd.openxmlformats-officedocument.drawingml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    cns = "http://schemas.openxmlformats.org/drawingml/2006/chart"
    sheet1 = (
        f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetData>'
        '<row r="1"><c r="B1" t="s"><v>0</v></c></row>'
        '<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>10</v></c><c r="C2"><v>1</v></c></row>'
        '<row r="3"><c r="A3" t="s"><v>2</v></c><c r="B3"><v>20</v></c><c r="C3"><v>2</v></c></row>'
        '<row r="4"><c r="A4" t="s"><v>3</v></c><c r="B4"><f>B2+B3</f><v>30</v></c><c r="C4"><v>3</v></c></row>'
        '</sheetData><drawing r:id="rId1"/></worksheet>'
    )
    sheet2 = f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData><drawing r:id="rId1"/></worksheet>'

    def num(ref, vals):
        pts = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(vals))
        return f'<c:numRef><c:f>{ref}</c:f><c:numCache><c:ptCount val="{len(vals)}"/>{pts}</c:numCache></c:numRef>'

    def ser(i, val="val"):
        cat = "" if val == "yVal" else '<c:cat><c:strRef><c:f>Data!$A$2:$A$4</c:f><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt><c:pt idx="2"><c:v>Q3</c:v></c:pt></c:strCache></c:strRef></c:cat>'
        x = f"<c:xVal>{num('Data!$C$2:$C$4', [1, 2, 3])}</c:xVal>" if val == "yVal" else ""
        return f'<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Data!$B$1</c:f></c:strRef></c:tx>{cat}{x}<c:{val}>{num("Data!$B$2:$B$4", [10, 20, 30])}</c:{val}></c:ser>'

    def chart(*groups):
        body = "".join(f"<c:{g}>{ser(0, 'yVal' if g == 'scatterChart' else 'val')}</c:{g}>" for g in groups)
        if "scatterChart" in groups:
            # openpyxl は散布図に axId と2つの軸が無いと開けない
            ax = lambda i, pos, cross: f'<c:valAx><c:axId val="{i}"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="{pos}"/><c:crossAx val="{cross}"/></c:valAx>'
            body = body.replace("</c:scatterChart>", '<c:axId val="1"/><c:axId val="2"/></c:scatterChart>') + ax(1, "b", 2) + ax(2, "l", 1)
        return f'{hdr}<c:chartSpace xmlns:c="{cns}" xmlns:a="{a}" xmlns:r="{rel}"><c:chart><c:plotArea><c:layout/>{body}</c:plotArea><c:legend><c:legendPos val="r"/></c:legend></c:chart></c:chartSpace>'

    q_val = num("'My ''Q'' Sheet'!$A$1", [7])
    charts = {
        1: chart("barChart"),
        2: chart("lineChart"),
        3: chart("pieChart"),
        4: chart("scatterChart"),
        5: chart("areaChart"),
        6: chart("radarChart"),
        7: chart("barChart", "lineChart"),
        8: f'{hdr}<c:chartSpace xmlns:c="{cns}"><c:chart><c:plotArea><c:barChart></c:plotArea></c:chart></c:chartSpace>',
        10: chart("bar3DChart"),
        11: f'{hdr}<c:chartSpace xmlns:c="{cns}"><c:chart><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:order val="0"/><c:val>{q_val}</c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>',
    }

    def frame(rid, uri=f"{cns}", el=f'c:chart xmlns:c="{cns}"'):
        return f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="{rid}" name="g{rid}"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="1" y="2"/><a:ext cx="7" cy="8"/></xdr:xfrm><a:graphic><a:graphicData uri="{uri}"><{el} r:id="rId{rid}"/></a:graphicData></a:graphic></xdr:graphicFrame>'

    def two(c0, r0, c1, r1, inner, off=(0, 0)):
        return f'<xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>{c0}</xdr:col><xdr:colOff>{off[0]}</xdr:colOff><xdr:row>{r0}</xdr:row><xdr:rowOff>{off[1]}</xdr:rowOff></xdr:from><xdr:to><xdr:col>{c1}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r1}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{inner}<xdr:clientData/></xdr:twoCellAnchor>'

    chartex = (
        '<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">'
        '<mc:Choice xmlns:cx1="http://schemas.microsoft.com/office/drawing/2015/9/8/chartex" Requires="cx1">'
        + frame(9, "http://schemas.microsoft.com/office/drawing/2014/chartex", 'cx:chart xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex"')
        + '</mc:Choice><mc:Fallback><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="99" name="fb"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr/></xdr:sp></mc:Fallback></mc:AlternateContent>'
    )
    pic = '<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="50" name="p"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId50"/></xdr:blipFill><xdr:spPr/></xdr:pic>'
    anchors = (
        two(0, 5, 5, 20, frame(1), (9525, 19050))
        + two(6, 5, 11, 20, frame(2))
        + f'<xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>22</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="3000000" cy="2000000"/>{frame(3)}<xdr:clientData/></xdr:oneCellAnchor>'
        + f'<xdr:absoluteAnchor><xdr:pos x="100" y="200"/><xdr:ext cx="4000000" cy="3000000"/>{frame(4)}<xdr:clientData/></xdr:absoluteAnchor>'
        + two(12, 5, 17, 20, frame(5))
        + two(12, 22, 17, 37, frame(6))
        + two(18, 5, 23, 20, frame(7))
        + two(18, 22, 23, 37, frame(8))
        + two(24, 5, 29, 20, chartex)
        + two(24, 22, 29, 37, frame(77))
        + two(30, 5, 32, 8, pic)
        + two(30, 22, 35, 37, frame(10))
    )
    drawing = f'{hdr}<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}" xmlns:r="{rel}">{anchors}</xdr:wsDr>'
    drels = "".join(f'<Relationship Id="rId{i}" Type="{rel}/chart" Target="../charts/chart{i}.xml"/>' for i in charts if i != 11)
    drels += '<Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2014/relationships/chartEx" Target="../charts/chartEx1.xml"/>'
    over = "".join(f'<Override PartName="/xl/charts/chart{i}.xml" ContentType="{dml}.chart+xml"/>' for i in charts)
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="{dml}.drawing+xml"/><Override PartName="/xl/drawings/drawing2.xml" ContentType="{dml}.drawing+xml"/>{over}<Override PartName="/xl/charts/chartEx1.xml" ContentType="application/vnd.ms-office.chartex+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="My \'Q\' Sheet" sheetId="2" r:id="rId2"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId4" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing1.xml"/></Relationships>',
        "xl/drawings/drawing1.xml": drawing,
        "xl/worksheets/_rels/sheet2.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing2.xml"/></Relationships>',
        "xl/drawings/drawing2.xml": f'{hdr}<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}" xmlns:r="{rel}">{two(1, 1, 4, 10, frame(1))}</xdr:wsDr>',
        "xl/drawings/_rels/drawing2.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/chart" Target="../charts/chart11.xml"/></Relationships>',
        "xl/drawings/_rels/drawing1.xml.rels": f'{hdr}<Relationships xmlns="{pk}">{drels}</Relationships>',
        "xl/charts/chartEx1.xml": f'{hdr}<cx:chartSpace xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall"/></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="4" uniqueCount="4"><si><t>Sales</t></si><si><t>Q1</t></si><si><t>Q2</t></si><si><t>Q3</t></si></sst>',
        "xl/worksheets/sheet1.xml": sheet1,
        "xl/worksheets/sheet2.xml": sheet2,
    }
    for i, x in charts.items():
        parts[f"xl/charts/chart{i}.xml"] = x
    with zipfile.ZipFile(OUT / "sheet_charts.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def pivot_basic():
    """Sheets 用: ピボットテーブル入りの .xlsx（SH-M4-3。zipfile で手組み）。Data の A1:D6（地域・品名・売上・数量）を
    1つのキャッシュにし、Pivot シートに2つの表: 表1 は行=地域・列=値・フィルター=品名(Apple)・値=売上の合計/個数/最大/最小と数量の平均、
    表2 は行=品名・値=数量の合計で地域の West を隠す。
    表1 は見出しを rowHeaderCaption・grandTotalCaption で英語に、表2 は既定（日本語版 Excel の行ラベル・総計）。
    出力セルは Excel の既定の形（コンパクト形式）で手で計算した値（SH-M4-4 の集計がこれと丸ごと一致する）。キャッシュに計算フィールド（databaseField="0"）が1つ。出力セルは手で書いた保存値。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    strings = ["Region", "Product", "Sales", "Qty", "East", "West", "Apple", "Pear", "Row Labels", "Grand Total",
               "Sum of Sales", "Count of Sales", "Average of Qty", "Max of Sales", "Min of Sales", "Sum of Qty",
               "行ラベル", "総計"]
    si = {t: i for i, t in enumerate(strings)}

    def cell(ref, v):
        if isinstance(v, str):
            return f'<c r="{ref}" t="s"><v>{si[v]}</v></c>'
        return f'<c r="{ref}"><v>{v}</v></c>'

    def rows(table):
        out = ""
        for r, vals in sorted(table.items()):
            out += f'<row r="{r}">' + "".join(cell(f"{c}{r}", v) for c, v in vals) + "</row>"
        return out

    data = [("East", "Apple", 10, 1), ("West", "Apple", 20, 2), ("East", "Pear", 30, 3), ("West", "Pear", 40, 4), ("East", "Apple", 50, 5)]
    t = {1: list(zip("ABCD", ["Region", "Product", "Sales", "Qty"]))}
    for i, row in enumerate(data):
        t[i + 2] = list(zip("ABCD", row))
    sheet1 = f'{hdr}<worksheet {ns}><sheetData>{rows(t)}</sheetData></worksheet>'
    p = {
        1: [("A", "Product"), ("B", "Apple")],
        3: [("A", "Row Labels"), ("B", "Sum of Sales"), ("C", "Count of Sales"), ("D", "Average of Qty"), ("E", "Max of Sales"), ("F", "Min of Sales"), ("H", "行ラベル"), ("I", "Sum of Qty")],
        4: [("A", "East"), ("B", 60), ("C", 2), ("D", 3), ("E", 50), ("F", 10), ("H", "Apple"), ("I", 6)],
        5: [("A", "West"), ("B", 20), ("C", 1), ("D", 2), ("E", 20), ("F", 20), ("H", "Pear"), ("I", 3)],
        6: [("A", "Grand Total"), ("B", 80), ("C", 3), ("D", 2.6666666666666665), ("E", 50), ("F", 10), ("H", "総計"), ("I", 9)],
    }
    sheet2 = f'{hdr}<worksheet {ns}><sheetData>{rows(p)}</sheetData></worksheet>'
    cache_def = (
        f'{hdr}<pivotCacheDefinition {ns} xmlns:r="{rel}" r:id="rId1" refreshOnLoad="1" createdVersion="6" refreshedVersion="6" minRefreshableVersion="3" recordCount="5">'
        '<cacheSource type="worksheet"><worksheetSource ref="A1:D6" sheet="Data"/></cacheSource><cacheFields count="5">'
        '<cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>'
        '<cacheField name="Product" numFmtId="0"><sharedItems count="2"><s v="Apple"/><s v="Pear"/></sharedItems></cacheField>'
        '<cacheField name="Sales" numFmtId="0"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="10" maxValue="50"/></cacheField>'
        '<cacheField name="Qty" numFmtId="0"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="1" maxValue="5" count="5"><n v="1"/><n v="2"/><n v="3"/><n v="4"/><n v="5"/></sharedItems></cacheField>'
        '<cacheField name="Bonus" numFmtId="0" formula="Sales*2" databaseField="0"/>'
        '</cacheFields></pivotCacheDefinition>'
    )
    regions, products = ["East", "West"], ["Apple", "Pear"]
    recs = "".join(f'<r><x v="{regions.index(r)}"/><x v="{products.index(pr)}"/><n v="{s}"/><x v="{q - 1}"/></r>' for r, pr, s, q in data)
    cache_rec = f'{hdr}<pivotCacheRecords {ns} xmlns:r="{rel}" count="5">{recs}</pivotCacheRecords>'

    def items(n, hidden=()):
        h = ' h="1"'
        body = "".join(f'<item x="{i}"{h if i in hidden else ""}/>' for i in range(n))
        return f'<items count="{n + 1}">{body}<item t="default"/></items>'

    table1 = (
        f'{hdr}<pivotTableDefinition {ns} name="PivotTable1" cacheId="1" rowHeaderCaption="Row Labels" grandTotalCaption="Grand Total" applyNumberFormats="0" applyBorderFormats="0" applyFontFormats="0" applyPatternFormats="0" applyAlignmentFormats="0" applyWidthHeightFormats="1" dataCaption="Values" updatedVersion="6" minRefreshableVersion="3" useAutoFormatting="1" itemPrintTitles="1" createdVersion="6" indent="0" outline="1" outlineData="1" multipleFieldFilters="0">'
        '<location ref="A3:F6" firstHeaderRow="0" firstDataRow="1" firstDataCol="1" rowPageCount="1" colPageCount="1"/>'
        f'<pivotFields count="5"><pivotField axis="axisRow" showAll="0">{items(2)}</pivotField><pivotField axis="axisPage" showAll="0">{items(2)}</pivotField>'
        '<pivotField dataField="1" showAll="0"/><pivotField dataField="1" showAll="0"/><pivotField dragToRow="0" dragToCol="0" dragToPage="0" showAll="0" defaultSubtotal="0"/></pivotFields>'
        '<rowFields count="1"><field x="0"/></rowFields><colFields count="1"><field x="-2"/></colFields>'
        '<pageFields count="1"><pageField fld="1" item="0" hier="-1"/></pageFields>'
        '<dataFields count="5"><dataField name="Sum of Sales" fld="2" baseField="0" baseItem="0"/>'
        '<dataField name="Count of Sales" fld="2" subtotal="count" baseField="0" baseItem="0"/>'
        '<dataField name="Average of Qty" fld="3" subtotal="average" baseField="0" baseItem="0"/>'
        '<dataField name="Max of Sales" fld="2" subtotal="max" baseField="0" baseItem="0"/>'
        '<dataField name="Min of Sales" fld="2" subtotal="min" baseField="0" baseItem="0"/></dataFields>'
        '<pivotTableStyleInfo name="PivotStyleLight16" showRowHeaders="1" showColHeaders="1" showRowStripes="0" showColStripes="0" showLastColumn="1"/></pivotTableDefinition>'
    )
    table2 = (
        f'{hdr}<pivotTableDefinition {ns} name="PivotTable2" cacheId="1" dataCaption="Values" updatedVersion="6" minRefreshableVersion="3" createdVersion="6" outline="1" outlineData="1">'
        '<location ref="H3:I6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>'
        f'<pivotFields count="5"><pivotField showAll="0">{items(2, hidden=(1,))}</pivotField><pivotField axis="axisRow" showAll="0">{items(2)}</pivotField>'
        '<pivotField showAll="0"/><pivotField dataField="1" showAll="0"/><pivotField showAll="0" defaultSubtotal="0"/></pivotFields>'
        '<rowFields count="1"><field x="1"/></rowFields>'
        '<dataFields count="1"><dataField name="Sum of Qty" fld="3" baseField="0" baseItem="0"/></dataFields></pivotTableDefinition>'
    )
    pt_rels = f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition1.xml"/></Relationships>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/><Override PartName="/xl/pivotCache/pivotCacheDefinition1.xml" ContentType="{ct}.pivotCacheDefinition+xml"/><Override PartName="/xl/pivotCache/pivotCacheRecords1.xml" ContentType="{ct}.pivotCacheRecords+xml"/><Override PartName="/xl/pivotTables/pivotTable1.xml" ContentType="{ct}.pivotTable+xml"/><Override PartName="/xl/pivotTables/pivotTable2.xml" ContentType="{ct}.pivotTable+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Pivot" sheetId="2" r:id="rId2"/></sheets><pivotCaches><pivotCache cacheId="1" r:id="rId5"/></pivotCaches></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId4" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId5" Type="{rel}/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition1.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet2.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/pivotTable" Target="../pivotTables/pivotTable1.xml"/><Relationship Id="rId2" Type="{rel}/pivotTable" Target="../pivotTables/pivotTable2.xml"/></Relationships>',
        "xl/pivotTables/_rels/pivotTable1.xml.rels": pt_rels,
        "xl/pivotTables/_rels/pivotTable2.xml.rels": pt_rels,
        "xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/pivotCacheRecords" Target="pivotCacheRecords1.xml"/></Relationships>',
        "xl/pivotCache/pivotCacheDefinition1.xml": cache_def,
        "xl/pivotCache/pivotCacheRecords1.xml": cache_rec,
        "xl/pivotTables/pivotTable1.xml": table1,
        "xl/pivotTables/pivotTable2.xml": table2,
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="{len(strings)}" uniqueCount="{len(strings)}">' + "".join(f"<si><t>{x}</t></si>" for x in strings) + "</sst>",
        "xl/worksheets/sheet1.xml": sheet1,
        "xl/worksheets/sheet2.xml": sheet2,
    }
    with zipfile.ZipFile(OUT / "pivot_basic.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def chart_edit():
    """Sheets 用: グラフの変更・移動の往復を見る .xlsx（SH-M4-2a。zipfile で手組み）。Data の A1:C4（分類 Q1〜Q3・売上・費用）。
    chart1 は Excel が書く形に近い棒（タイトル・凡例・値の軸のタイトル・txPr・chartSpace の spPr・extLst・printSettings）を
    twoCellAnchor に、chart2 は折れ線を oneCellAnchor に置く。2枚目のシート Other に drawing は無い。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    dml = "application/vnd.openxmlformats-officedocument.drawingml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    cns = "http://schemas.openxmlformats.org/drawingml/2006/chart"
    strings = ["売上", "費用", "Q1", "Q2", "Q3"]

    def s(r, i):
        return f'<c r="{r}" t="s"><v>{i}</v></c>'

    sheet1 = (
        f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetData>'
        f'<row r="1">{s("B1", 0)}{s("C1", 1)}</row>'
        f'<row r="2">{s("A2", 2)}<c r="B2"><v>10</v></c><c r="C2"><v>5</v></c></row>'
        f'<row r="3">{s("A3", 3)}<c r="B3"><v>20</v></c><c r="C3"><v>6</v></c></row>'
        f'<row r="4">{s("A4", 4)}<c r="B4"><v>30</v></c><c r="C4"><v>7</v></c></row>'
        '</sheetData><drawing r:id="rId1"/></worksheet>'
    )
    sheet2 = f'{hdr}<worksheet {ns}><sheetData/></worksheet>'

    def num(ref, vals):
        pts = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(vals))
        return f'<c:numRef><c:f>{ref}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{len(vals)}"/>{pts}</c:numCache></c:numRef>'

    cat = '<c:cat><c:strRef><c:f>Data!$A$2:$A$4</c:f><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt><c:pt idx="2"><c:v>Q3</c:v></c:pt></c:strCache></c:strRef></c:cat>'

    def ser(i, col, name, vals, color, extra=""):
        return (
            f'<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Data!${col}$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx>'
            f'<c:spPr><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></c:spPr>{extra}{cat}<c:val>{num(f"Data!${col}$2:${col}$4", vals)}</c:val></c:ser>'
        )

    txpr = '<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="900"/></a:pPr><a:endParaRPr lang="ja-JP"/></a:p></c:txPr>'
    ax_title = '<c:title><c:tx><c:rich><a:bodyPr rot="-5400000" vert="horz"/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:r><a:rPr lang="ja-JP"/><a:t>金額</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>'
    chart1 = (
        f'{hdr}<c:chartSpace xmlns:c="{cns}" xmlns:a="{a}" xmlns:r="{rel}"><c:date1904 val="0"/><c:lang val="ja-JP"/><c:roundedCorners val="0"/>'
        '<c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1400" b="0"/></a:pPr><a:r><a:rPr lang="ja-JP"/><a:t>売上と費用</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>'
        '<c:autoTitleDeleted val="0"/><c:plotArea><c:layout/>'
        '<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>'
        + ser(0, "B", "売上", [10, 20, 30], "4472C4", '<c:invertIfNegative val="0"/>')
        + ser(1, "C", "費用", [5, 6, 7], "ED7D31", '<c:invertIfNegative val="0"/>')
        + '<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>'
        '<c:gapWidth val="219"/><c:overlap val="-27"/><c:axId val="111"/><c:axId val="222"/></c:barChart>'
        '<c:catAx><c:axId val="111"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/>'
        f'{txpr}<c:crossAx val="222"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx>'
        f'<c:valAx><c:axId val="222"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/>{ax_title}<c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/>'
        f'{txpr}<c:crossAx val="111"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>'
        '<c:spPr><a:noFill/></c:spPr></c:plotArea>'
        '<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend><c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart>'
        '<c:spPr><a:solidFill><a:schemeClr val="bg1"/></a:solidFill></c:spPr>'
        f'{txpr}<c:printSettings><c:headerFooter/><c:pageMargins b="0.75" l="0.7" r="0.7" t="0.75" header="0.3" footer="0.3"/><c:pageSetup/></c:printSettings>'
        '<c:extLst><c:ext uri="{781A3756-C4B2-4CAC-9D66-4F8BD8637D16}" xmlns:c16r3="http://schemas.microsoft.com/office/drawing/2017/03/chart"><c16r3:dataDisplayOptions16><c16r3:dispNaAsBlank val="1"/></c16r3:dataDisplayOptions16></c:ext></c:extLst>'
        '</c:chartSpace>'
    )
    chart2 = (
        f'{hdr}<c:chartSpace xmlns:c="{cns}" xmlns:a="{a}" xmlns:r="{rel}"><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>'
        '<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>'
        + ser(0, "B", "売上", [10, 20, 30], "70AD47", '<c:marker><c:symbol val="none"/></c:marker>')
        + '<c:marker val="1"/><c:axId val="333"/><c:axId val="444"/></c:lineChart>'
        '<c:catAx><c:axId val="333"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="444"/></c:catAx>'
        '<c:valAx><c:axId val="444"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:crossAx val="333"/></c:valAx>'
        '</c:plotArea><c:plotVisOnly val="1"/></c:chart></c:chartSpace>'
    )

    def frame(i):
        return f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="{i + 1}" name="グラフ {i}"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="{cns}"><c:chart xmlns:c="{cns}" r:id="rId{i}"/></a:graphicData></a:graphic></xdr:graphicFrame>'

    drawing = (
        f'{hdr}<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}" xmlns:r="{rel}">'
        f'<xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>4</xdr:col><xdr:colOff>95250</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>19050</xdr:rowOff></xdr:from><xdr:to><xdr:col>11</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>16</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{frame(1)}<xdr:clientData/></xdr:twoCellAnchor>'
        f'<xdr:oneCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>18</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="4572000" cy="2743200"/>{frame(2)}<xdr:clientData/></xdr:oneCellAnchor>'
        '</xdr:wsDr>'
    )
    over = "".join(f'<Override PartName="/xl/charts/chart{i}.xml" ContentType="{dml}.chart+xml"/>' for i in (1, 2))
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="{dml}.drawing+xml"/>{over}</Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId4" Type="{rel}/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing1.xml"/></Relationships>',
        "xl/drawings/drawing1.xml": drawing,
        "xl/drawings/_rels/drawing1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/chart" Target="../charts/chart1.xml"/><Relationship Id="rId2" Type="{rel}/chart" Target="../charts/chart2.xml"/></Relationships>',
        "xl/charts/chart1.xml": chart1,
        "xl/charts/chart2.xml": chart2,
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/sharedStrings.xml": f'{hdr}<sst {ns} count="{len(strings)}" uniqueCount="{len(strings)}">' + "".join(f"<si><t>{x}</t></si>" for x in strings) + "</sst>",
        "xl/worksheets/sheet1.xml": sheet1,
        "xl/worksheets/sheet2.xml": sheet2,
    }
    with zipfile.ZipFile(OUT / "chart_edit.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def sheet_ops():
    """Sheets 用: シートの追加・削除・名前変更・並べ替えの保存を見る .xlsx（SH-M5-1b。zipfile で手組み）。
    Data（A1:A3=1,2,3）・Calc（Data と Notes を指す数式・共有の式・Calc の印刷範囲・Data を指すグラフ）・
    Notes（A1=5、コメントと vmlDrawing、Notes だけに効く名前 Memo）。全体の名前 Total=Data!$A$1、
    activeTab=1、calcChain、docProps/app.xml（ワークシート 3・名前付き一覧 1）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    dml = "application/vnd.openxmlformats-officedocument.drawingml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    cns = "http://schemas.openxmlformats.org/drawingml/2006/chart"
    vt = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"
    data = (f'{hdr}<worksheet {ns}><sheetData>'
            '<row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>2</v></c></row><row r="3"><c r="A3"><v>3</v></c></row>'
            '</sheetData></worksheet>')
    calc = (f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetData>'
            '<row r="1"><c r="A1"><f>Data!A1*2</f><v>2</v></c><c r="B1"><f>SUM(\'Data\'!A1:A3)</f><v>6</v></c><c r="C1"><f>Notes!A1+1</f><v>6</v></c></row>'
            '<row r="2"><c r="A2"><f t="shared" ref="A2:A3" si="0">Data!A2+10</f><v>12</v></c><c r="B2" t="str"><f>"x"&amp;A1</f><v>x2</v></c></row>'
            '<row r="3"><c r="A3"><f t="shared" si="0"/><v>13</v></c><c r="B3"><f>Total</f><v>1</v></c></row>'
            '</sheetData><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><drawing r:id="rId1"/></worksheet>')
    notes = (f'{hdr}<worksheet {ns} xmlns:r="{rel}"><sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData>'
             '<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><legacyDrawing r:id="rId2"/></worksheet>')
    chart = (f'{hdr}<c:chartSpace xmlns:c="{cns}" xmlns:a="{a}" xmlns:r="{rel}"><c:chart><c:plotArea><c:layout/>'
             '<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>'
             '<c:ser><c:idx val="0"/><c:order val="0"/><c:val><c:numRef><c:f>Data!$A$1:$A$3</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="3"/>'
             '<c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>2</c:v></c:pt><c:pt idx="2"><c:v>3</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>'
             '<c:axId val="1"/><c:axId val="2"/></c:barChart>'
             '<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>'
             '<c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>'
             '</c:plotArea></c:chart></c:chartSpace>')
    drawing = (f'{hdr}<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}" xmlns:r="{rel}">'
               '<xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>'
               '<xdr:to><xdr:col>10</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>15</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>'
               f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="グラフ 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
               f'<a:graphic><a:graphicData uri="{cns}"><c:chart xmlns:c="{cns}" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>')
    comments = (f'{hdr}<comments {ns}><authors><author>me</author></authors><commentList>'
                '<comment ref="A1" authorId="0"><text><r><t>memo</t></r></text></comment></commentList></comments>')
    vml = ('<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">'
           '<v:shape type="#_x0000_t202" style="position:absolute;visibility:hidden"><x:ClientData ObjectType="Note"><x:Row>0</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>')
    app = (f'{hdr}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="{vt}"><Application>Microsoft Excel</Application>'
           '<HeadingPairs><vt:vector size="4" baseType="variant"><vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>3</vt:i4></vt:variant>'
           '<vt:variant><vt:lpstr>名前付き一覧</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant></vt:vector></HeadingPairs>'
           '<TitlesOfParts><vt:vector size="4" baseType="lpstr"><vt:lpstr>Data</vt:lpstr><vt:lpstr>Calc</vt:lpstr><vt:lpstr>Notes</vt:lpstr><vt:lpstr>Calc!Print_Area</vt:lpstr></vt:vector></TitlesOfParts></Properties>')
    workbook = (f'{hdr}<workbook {ns} xmlns:r="{rel}"><bookViews><workbookView xWindow="0" yWindow="0" windowWidth="20000" windowHeight="10000" activeTab="1"/></bookViews>'
                '<sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Calc" sheetId="2" r:id="rId2"/><sheet name="Notes" sheetId="3" r:id="rId3"/></sheets>'
                '<definedNames><definedName name="_xlnm.Print_Area" localSheetId="1">Calc!$A$1:$C$3</definedName>'
                '<definedName name="Memo" localSheetId="2">Notes!$A$1</definedName><definedName name="Total">Data!$A$1</definedName></definedNames>'
                '<calcPr calcId="191029"/></workbook>')
    over = "".join(f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="{ct}.worksheet+xml"/>' for i in (1, 2, 3))
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
                               f'<Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/>{over}<Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/>'
                               f'<Override PartName="/xl/calcChain.xml" ContentType="{ct}.calcChain+xml"/><Override PartName="/xl/comments1.xml" ContentType="{ct}.comments+xml"/>'
                               f'<Override PartName="/xl/drawings/drawing1.xml" ContentType="{dml}.drawing+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="{dml}.chart+xml"/>'
                               '<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/><Relationship Id="rId2" Type="{rel}/extended-properties" Target="docProps/app.xml"/></Relationships>',
        "docProps/app.xml": app,
        "xl/workbook.xml": workbook,
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/worksheet" Target="worksheets/sheet3.xml"/><Relationship Id="rId4" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId5" Type="{rel}/calcChain" Target="calcChain.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet2.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing1.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet3.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/comments" Target="../comments1.xml"/><Relationship Id="rId2" Type="{rel}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>',
        "xl/drawings/drawing1.xml": drawing,
        "xl/drawings/_rels/drawing1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/chart" Target="../charts/chart1.xml"/></Relationships>',
        "xl/charts/chart1.xml": chart,
        "xl/comments1.xml": comments,
        "xl/drawings/vmlDrawing1.vml": vml,
        "xl/calcChain.xml": f'{hdr}<calcChain {ns}><c r="A1" i="2"/><c r="B1"/><c r="C1"/><c r="A2"/><c r="A3"/><c r="B2"/><c r="B3"/></calcChain>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
        "xl/worksheets/sheet1.xml": data,
        "xl/worksheets/sheet2.xml": calc,
        "xl/worksheets/sheet3.xml": notes,
    }
    with zipfile.ZipFile(OUT / "sheet_ops.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def struct_save():
    """Sheets 用: 行・列の挿入削除の保存を見る .xlsx（SH-M5-1c。zipfile で手組み）。
    Data: A1:A5=1..5、B1=SUM(A1:A5)、C1:C3 共有の式 A1*2、B4=A4+Other!A1、A6=SUM($A$1:$A$5)、
    D1=_xlfn.CONCAT(A1,"x")、表 T1（F1:G4）、結合 B5:C6、式のある条件付き書式（A1:A5）、入力規則（D1:D5）、
    ハイパーリンク（A5）、A4 のコメントと VML、グラフ（Data!$A$1:$A$5、H2〜M11）、cols、dimension。
    Other: A1=100、B1=SUM(Data!A1:A5)、B2=Data!B4。印刷範囲 Data!$A$1:$D$6、名前 Total=Data!$A$5、calcChain。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    dml = "application/vnd.openxmlformats-officedocument.drawingml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    a = "http://schemas.openxmlformats.org/drawingml/2006/main"
    cns = "http://schemas.openxmlformats.org/drawingml/2006/chart"

    def s_(r, t):
        return f'<c r="{r}" t="inlineStr"><is><t>{t}</t></is></c>'

    data = (f'{hdr}<worksheet {ns} xmlns:r="{rel}"><dimension ref="A1:G6"/><sheetViews><sheetView workbookViewId="0"/></sheetViews>'
            '<sheetFormatPr defaultRowHeight="15"/><cols><col min="2" max="3" width="12.7109375" customWidth="1"/><col min="4" max="4" width="20.7109375" customWidth="1"/></cols><sheetData>'
            '<row r="1" spans="1:7"><c r="A1"><v>1</v></c><c r="B1"><f>SUM(A1:A5)</f><v>15</v></c><c r="C1"><f t="shared" ref="C1:C3" si="0">A1*2</f><v>2</v></c>'
            f'<c r="D1" t="str"><f>_xlfn.CONCAT(A1,"x")</f><v>1x</v></c>{s_("F1", "k")}{s_("G1", "v")}</row>'
            '<row r="2" spans="1:7"><c r="A2"><v>2</v></c><c r="C2"><f t="shared" si="0"/><v>4</v></c><c r="F2"><v>1</v></c><c r="G2"><v>10</v></c></row>'
            '<row r="3" spans="1:7" ht="20" customHeight="1"><c r="A3"><v>3</v></c><c r="C3"><f t="shared" si="0"/><v>6</v></c><c r="F3"><v>2</v></c><c r="G3"><v>20</v></c></row>'
            '<row r="4" spans="1:7"><c r="A4"><v>4</v></c><c r="B4"><f>A4+Other!A1</f><v>104</v></c><c r="F4"><v>3</v></c><c r="G4"><v>30</v></c></row>'
            '<row r="5" spans="1:7"><c r="A5"><v>5</v></c></row>'
            '<row r="6" spans="1:7"><c r="A6"><f>SUM($A$1:$A$5)</f><v>15</v></c></row>'
            '</sheetData><mergeCells count="1"><mergeCell ref="B5:C6"/></mergeCells>'
            '<conditionalFormatting sqref="A1:A5"><cfRule type="expression" dxfId="0" priority="1"><formula>A1&gt;$A$3</formula></cfRule></conditionalFormatting>'
            '<dataValidations count="1"><dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="D1:D5"><formula1>$A$1:$A$5</formula1></dataValidation></dataValidations>'
            '<hyperlinks><hyperlink ref="A5" r:id="rId3"/></hyperlinks>'
            '<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>'
            '<drawing r:id="rId1"/><legacyDrawing r:id="rId2"/><tableParts count="1"><tablePart r:id="rId4"/></tableParts></worksheet>')
    other = (f'{hdr}<worksheet {ns}><sheetData><row r="1"><c r="A1"><v>100</v></c><c r="B1"><f>SUM(Data!A1:A5)</f><v>15</v></c></row>'
             '<row r="2"><c r="B2"><f>Data!B4</f><v>104</v></c></row></sheetData></worksheet>')
    chart = (f'{hdr}<c:chartSpace xmlns:c="{cns}" xmlns:a="{a}" xmlns:r="{rel}"><c:chart><c:plotArea><c:layout/>'
             '<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>'
             '<c:ser><c:idx val="0"/><c:order val="0"/><c:val><c:numRef><c:f>Data!$A$1:$A$5</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="5"/>'
             + "".join(f'<c:pt idx="{i}"><c:v>{i + 1}</c:v></c:pt>' for i in range(5)) +
             '</c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>'
             '<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>'
             '<c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>'
             '</c:plotArea></c:chart></c:chartSpace>')
    drawing = (f'{hdr}<xdr:wsDr xmlns:xdr="{xdr}" xmlns:a="{a}" xmlns:r="{rel}">'
               '<xdr:twoCellAnchor><xdr:from><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>'
               '<xdr:to><xdr:col>12</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>10</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>'
               f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
               f'<a:graphic><a:graphicData uri="{cns}"><c:chart xmlns:c="{cns}" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>')
    comments = (f'{hdr}<comments {ns}><authors><author>me</author></authors><commentList>'
                '<comment ref="A4" authorId="0"><text><r><t>memo</t></r></text></comment></commentList></comments>')
    vml = ('<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">'
           '<v:shape type="#_x0000_t202" style="position:absolute;visibility:hidden"><x:ClientData ObjectType="Note"><x:MoveWithCells/>'
           '<x:Anchor>1, 15, 2, 10, 3, 15, 6, 4</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>3</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>')
    table = (f'{hdr}<table {ns} id="1" name="T1" displayName="T1" ref="F1:G4"><autoFilter ref="F1:G4"/><tableColumns count="2">'
             '<tableColumn id="1" name="k"/><tableColumn id="2" name="v"/></tableColumns>'
             '<tableStyleInfo name="TableStyleMedium2" showFirstColumn="0" showLastColumn="0" showRowStripes="1" showColumnStripes="0"/></table>')
    workbook = (f'{hdr}<workbook {ns} xmlns:r="{rel}"><bookViews><workbookView xWindow="0" yWindow="0" windowWidth="20000" windowHeight="10000"/></bookViews>'
                '<sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets>'
                '<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Data!$A$1:$D$6</definedName><definedName name="Total">Data!$A$5</definedName></definedNames>'
                '<calcPr calcId="191029"/></workbook>')
    over = "".join(f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="{ct}.worksheet+xml"/>' for i in (1, 2))
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
                               f'<Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/>{over}<Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/>'
                               f'<Override PartName="/xl/calcChain.xml" ContentType="{ct}.calcChain+xml"/><Override PartName="/xl/comments1.xml" ContentType="{ct}.comments+xml"/>'
                               f'<Override PartName="/xl/tables/table1.xml" ContentType="{ct}.table+xml"/>'
                               f'<Override PartName="/xl/drawings/drawing1.xml" ContentType="{dml}.drawing+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="{dml}.chart+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": workbook,
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId4" Type="{rel}/calcChain" Target="calcChain.xml"/></Relationships>',
        "xl/worksheets/_rels/sheet1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="{rel}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>'
                                               f'<Relationship Id="rId3" Type="{rel}/hyperlink" Target="https://example.com/" TargetMode="External"/><Relationship Id="rId4" Type="{rel}/table" Target="../tables/table1.xml"/><Relationship Id="rId5" Type="{rel}/comments" Target="../comments1.xml"/></Relationships>',
        "xl/drawings/drawing1.xml": drawing,
        "xl/drawings/_rels/drawing1.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/chart" Target="../charts/chart1.xml"/></Relationships>',
        "xl/charts/chart1.xml": chart,
        "xl/comments1.xml": comments,
        "xl/drawings/vmlDrawing1.vml": vml,
        "xl/tables/table1.xml": table,
        "xl/calcChain.xml": f'{hdr}<calcChain {ns}><c r="B1" i="1"/><c r="C1"/><c r="D1"/><c r="C2"/><c r="C3"/><c r="B4"/><c r="A6"/><c r="B1" i="2"/><c r="B2"/></calcChain>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>',
        "xl/worksheets/sheet1.xml": data,
        "xl/worksheets/sheet2.xml": other,
    }
    with zipfile.ZipFile(OUT / "struct_save.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def hidden_tabs():
    """Sheets 用: 非表示のシートとタブの色（SH-M5-5u6c。zipfile で手組み）。4枚とも A1 に「apple」、B1 に数値。
    Main（表示・色なし）、Hid（state="hidden"・タブ FFFF0000）、Secret（state="veryHidden"・タブ FF0070C0）、
    Tinted（表示・タブ FF00B050）。"""
    import zipfile

    ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    ct = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    sheets = [("Main", "", ""), ("Hid", ' state="hidden"', '<tabColor rgb="FFFF0000"/>'),
              ("Secret", ' state="veryHidden"', '<tabColor rgb="FF0070C0"/>'), ("Tinted", "", '<tabColor rgb="FF00B050"/>')]

    def ws(i, pr):
        pr = f"<sheetPr>{pr}</sheetPr>" if pr else ""
        return (f'{hdr}<worksheet {ns}>{pr}<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>apple</t></is></c>'
                f'<c r="B1"><v>{i + 1}</v></c></row></sheetData></worksheet>')

    book_sheets = "".join(f'<sheet name="{n}" sheetId="{i + 1}"{st} r:id="rId{i + 1}"/>' for i, (n, st, _) in enumerate(sheets))
    over = "".join(f'<Override PartName="/xl/worksheets/sheet{i + 1}.xml" ContentType="{ct}.worksheet+xml"/>' for i in range(4))
    rels = "".join(f'<Relationship Id="rId{i + 1}" Type="{rel}/worksheet" Target="worksheets/sheet{i + 1}.xml"/>' for i in range(4))
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                               f'<Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/>{over}<Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'{hdr}<workbook {ns} xmlns:r="{rel}"><sheets>{book_sheets}</sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'{hdr}<Relationships xmlns="{pk}">{rels}<Relationship Id="rId9" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": f'{hdr}<styleSheet {ns}><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>',
    }
    for i, (_, _, pr) in enumerate(sheets):
        parts[f"xl/worksheets/sheet{i + 1}.xml"] = ws(i, pr)
    with zipfile.ZipFile(OUT / "hidden_tabs.xlsx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def writer_basic():
    """Writer 用: 段落とラン・見出しスタイル・入れ子の番号・ページをまたぐ表（見出し行の繰り返し）の .docx（zipfile で手組み）。"""
    import zipfile
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    ct = "application/vnd.openxmlformats-officedocument.wordprocessingml"

    def p(text, style=None, num=None, bold=False):
        ppr = (f'<w:pStyle w:val="{style}"/>' if style else "") + (f'<w:numPr><w:ilvl w:val="{num[1]}"/><w:numId w:val="{num[0]}"/></w:numPr>' if num else "")
        rpr = "<w:rPr><w:b/></w:rPr>" if bold else ""
        return f'<w:p><w:pPr>{ppr}</w:pPr><w:r>{rpr}<w:t xml:space="preserve">{text}</w:t></w:r></w:p>'

    rows = '<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>項目</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>値</w:t></w:r></w:p></w:tc></w:tr>'
    for i in range(80):
        rows += f'<w:tr><w:tc><w:p><w:r><w:t>行{i + 1}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{i * 7}</w:t></w:r></w:p></w:tc></w:tr>'
    body = (p("見出しの例", "Heading1") + p("本文の段落です。") + p("太字と", bold=True)
            + '<w:p><w:r><w:t>通常</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>斜体&amp;記号</w:t></w:r></w:p>'
            + p("番号1", num=(1, 0)) + p("番号1-1", num=(1, 1)) + p("番号2", num=(1, 0))
            + f'<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>'
            + '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>')
    lvl = lambda i, f: f'<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="{f}"/><w:lvlJc w:val="left"/></w:lvl>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                               f'<Override PartName="/word/document.xml" ContentType="{ct}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="{ct}.numbering+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="word/document.xml"/></Relationships>',
        "word/_rels/document.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{rel}/numbering" Target="numbering.xml"/></Relationships>',
        "word/document.xml": f'{hdr}<w:document xmlns:w="{w}" xmlns:r="{rel}"><w:body>{body}</w:body></w:document>',
        "word/styles.xml": f'{hdr}<w:styles xmlns:w="{w}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>'
                           '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>'
                           '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style></w:styles>',
        "word/numbering.xml": f'{hdr}<w:numbering xmlns:w="{w}"><w:abstractNum w:abstractNumId="0">{lvl(0, "%1.")}{lvl(1, "%1.%2")}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>',
    }
    with zipfile.ZipFile(OUT / "writer_basic.docx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def writer_layout():
    """Writer 用 その2: 3つのセクション（連続・2段組み・横向き）・先頭ページ別と奇数偶数別のヘッダーフッター・脚注と文末脚注・行内と浮動（四角・背面）の画像・外部の画像参照。"""
    import zipfile
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    ct = "application/vnd.openxmlformats-officedocument.wordprocessingml"
    ns = f'xmlns:w="{w}" xmlns:r="{rel}" xmlns:wp="{wp}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'

    def para(text, ppr=""):
        return f'<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>'

    def pic(rid, kind):
        ext = '<wp:extent cx="952500" cy="714375"/>'
        graphic = (f'<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">'
                   f'<pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>')
        if kind == "inline":
            d = f'<wp:inline>{ext}<wp:docPr id="1" name="inline"/>{graphic}</wp:inline>'
        else:
            wrap = '<wp:wrapSquare wrapText="bothSides"/>' if kind == "square" else '<wp:wrapNone/>'
            behind = "1" if kind == "behind" else "0"
            d = (f'<wp:anchor behindDoc="{behind}"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>914400</wp:posOffset></wp:positionH>'
                 f'<wp:positionV relativeFrom="paragraph"><wp:posOffset>457200</wp:posOffset></wp:positionV>{ext}{wrap}<wp:docPr id="2" name="{kind}"/>{graphic}</wp:anchor>')
        return f'<w:p><w:r><w:drawing>{d}</w:drawing></w:r></w:p>'

    pg = lambda w_, h_, o="": f'<w:pgSz w:w="{w_}" w:h="{h_}"{o}/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>'
    refs = ''.join(f'<w:{k}Reference w:type="{t}" r:id="{i}"/>' for k, t, i in
                   [("header", "default", "rId10"), ("header", "first", "rId11"), ("header", "even", "rId12"), ("footer", "default", "rId13"), ("footer", "even", "rId14")])
    fn_ref = '<w:p><w:r><w:t>脚注つき</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>'
    body = (para("セクション1")
            + para("1の終わり", f'<w:sectPr>{refs}{pg(11906, 16838)}<w:titlePg/></w:sectPr>')
            + fn_ref + pic("rId20", "inline") + pic("rId20", "square") + pic("rId20", "behind") + pic("rId21", "inline")
            + para("2段組みの本文", f'<w:sectPr><w:type w:val="continuous"/>{pg(11906, 16838)}<w:cols w:num="2" w:space="720"/></w:sectPr>')
            + para("セクション3（横向き）")
            + f'<w:sectPr><w:type w:val="nextPage"/>{pg(16838, 11906, " w:orient=" + chr(34) + "landscape" + chr(34))}</w:sectPr>')
    note = lambda tag, i, t: f'<w:{tag} w:id="{i}"><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:{tag}>'
    sep = lambda tag: (f'<w:{tag} w:type="separator" w:id="0"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}>'
                       f'<w:{tag} w:type="continuationSeparator" w:id="1"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}>')
    hf = lambda tag, t: f'{hdr}<w:{tag} {ns}><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:{tag}>'
    r_ = lambda i, t, tgt, ext="": f'<Relationship Id="{i}" Type="{rel}/{t}" Target="{tgt}"{ext}/>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
                               f'<Override PartName="/word/document.xml" ContentType="{ct}.document.main+xml"/><Override PartName="/word/settings.xml" ContentType="{ct}.settings+xml"/>'
                               f'<Override PartName="/word/footnotes.xml" ContentType="{ct}.footnotes+xml"/><Override PartName="/word/endnotes.xml" ContentType="{ct}.endnotes+xml"/>'
                               + "".join(f'<Override PartName="/word/header{i}.xml" ContentType="{ct}.header+xml"/>' for i in (1, 2, 3))
                               + "".join(f'<Override PartName="/word/footer{i}.xml" ContentType="{ct}.footer+xml"/>' for i in (1, 2)) + '</Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}">{r_("rId1", "officeDocument", "word/document.xml")}</Relationships>',
        "word/_rels/document.xml.rels": f'{hdr}<Relationships xmlns="{pk}">{r_("rId2", "settings", "settings.xml")}{r_("rId3", "footnotes", "footnotes.xml")}{r_("rId4", "endnotes", "endnotes.xml")}'
                                        f'{r_("rId10", "header", "header1.xml")}{r_("rId11", "header", "header2.xml")}{r_("rId12", "header", "header3.xml")}{r_("rId13", "footer", "footer1.xml")}{r_("rId14", "footer", "footer2.xml")}'
                                        f'{r_("rId20", "image", "media/image1.png")}{r_("rId21", "image", "https://example.com/x.png", " TargetMode=" + chr(34) + "External" + chr(34))}</Relationships>',
        "word/document.xml": f'{hdr}<w:document {ns}><w:body>{body}</w:body></w:document>',
        "word/settings.xml": f'{hdr}<w:settings xmlns:w="{w}"><w:evenAndOddHeaders/></w:settings>',
        "word/footnotes.xml": f'{hdr}<w:footnotes xmlns:w="{w}">{sep("footnote")}{note("footnote", 2, "脚注の本文")}</w:footnotes>',
        "word/endnotes.xml": f'{hdr}<w:endnotes xmlns:w="{w}">{sep("endnote")}{note("endnote", 2, "文末脚注の本文")}</w:endnotes>',
        "word/header1.xml": hf("hdr", "標準ヘッダー"), "word/header2.xml": hf("hdr", "先頭ヘッダー"), "word/header3.xml": hf("hdr", "偶数ヘッダー"),
        "word/footer1.xml": hf("ftr", "標準フッター"), "word/footer2.xml": hf("ftr", "偶数フッター"),
        "word/media/image1.png": png(32, 24, (0x40, 0x80, 0xC0)),
    }
    with zipfile.ZipFile(OUT / "writer_layout.docx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def writer_poc():
    """Writer 用 その3（POC-002）: 変更履歴・コメント・目次（sdt+フィールド）・単純/複合フィールド・脚注がそろった .docx。"""
    import zipfile
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    ct = "application/vnd.openxmlformats-officedocument.wordprocessingml"
    a = 'w:author="me" w:date="2024-01-01T00:00:00Z"'
    t = lambda x: f'<w:r><w:t xml:space="preserve">{x}</w:t></w:r>'
    fld = lambda instr, shown: (f'<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {instr} </w:instrText></w:r>'
                                f'<w:r><w:fldChar w:fldCharType="separate"/></w:r>{t(shown)}<w:r><w:fldChar w:fldCharType="end"/></w:r>')
    toc = ('<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>'
           f'<w:p>{fld("TOC \\o &quot;1-3&quot; \\h", "第1章 変更履歴 1")}</w:p></w:sdtContent></w:sdt>')
    body = (toc
            + '<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:bookmarkStart w:id="0" w:name="_Toc1"/>' + t("第1章 変更履歴") + '<w:bookmarkEnd w:id="0"/></w:p>'
            + f'<w:p>{t("残る文と")}<w:ins w:id="1" {a}>{t("挿入された文")}</w:ins><w:del w:id="2" {a}><w:r><w:delText>削除された文</w:delText></w:r></w:del></w:p>'
            + '<w:p><w:commentRangeStart w:id="0"/>' + t("コメント付きの文") + '<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r></w:p>'
            + f'<w:p>{t("ページ ")}<w:fldSimple w:instr=" PAGE ">{t("1")}</w:fldSimple>{t(" / ")}{fld("NUMPAGES", "1")}</w:p>'
            + f'<w:p>{t("脚注つき")}<w:r><w:footnoteReference w:id="2"/></w:r></w:p>'
            + '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>')
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                               f'<Override PartName="/word/document.xml" ContentType="{ct}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{ct}.styles+xml"/>'
                               f'<Override PartName="/word/comments.xml" ContentType="{ct}.comments+xml"/><Override PartName="/word/footnotes.xml" ContentType="{ct}.footnotes+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="word/document.xml"/></Relationships>',
        "word/_rels/document.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{rel}/comments" Target="comments.xml"/><Relationship Id="rId3" Type="{rel}/footnotes" Target="footnotes.xml"/></Relationships>',
        "word/document.xml": f'{hdr}<w:document xmlns:w="{w}" xmlns:r="{rel}"><w:body>{body}</w:body></w:document>',
        "word/styles.xml": f'{hdr}<w:styles xmlns:w="{w}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>'
                           '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:rPr><w:b/></w:rPr></w:style></w:styles>',
        "word/comments.xml": f'{hdr}<w:comments xmlns:w="{w}"><w:comment w:id="0" {a} w:initials="T"><w:p><w:r><w:t>コメントの本文</w:t></w:r></w:p></w:comment></w:comments>',
        "word/footnotes.xml": f'{hdr}<w:footnotes xmlns:w="{w}"><w:footnote w:type="separator" w:id="0"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>'
                              '<w:footnote w:type="continuationSeparator" w:id="1"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>'
                              '<w:footnote w:id="2"><w:p><w:r><w:t>脚注の本文</w:t></w:r></w:p></w:footnote></w:footnotes>',
    }
    with zipfile.ZipFile(OUT / "writer_poc.docx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


def writer_30pages():
    """Writer 用（POC-003）: 30ページ前後の自作の .docx。見出し付きの章 10 個、各章に本文 12 段落（A4・余白 1 インチ・11pt）。"""
    import zipfile
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    pk = "http://schemas.openxmlformats.org/package/2006/relationships"
    hdr = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    ct = "application/vnd.openxmlformats-officedocument.wordprocessingml"
    sentence = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。"
    body = ""
    for c in range(10):
        body += f'<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>第{c + 1}章</w:t></w:r></w:p>'
        for i in range(12):
            body += f'<w:p><w:r><w:t>{sentence * 6}</w:t></w:r></w:p>'
    body += '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>'
    parts = {
        "[Content_Types].xml": f'{hdr}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                               f'<Override PartName="/word/document.xml" ContentType="{ct}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{ct}.styles+xml"/></Types>',
        "_rels/.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="word/document.xml"/></Relationships>',
        "word/_rels/document.xml.rels": f'{hdr}<Relationships xmlns="{pk}"><Relationship Id="rId1" Type="{rel}/styles" Target="styles.xml"/></Relationships>',
        "word/document.xml": f'{hdr}<w:document xmlns:w="{w}" xmlns:r="{rel}"><w:body>{body}</w:body></w:document>',
        "word/styles.xml": f'{hdr}<w:styles xmlns:w="{w}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>'
                           '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>'
                           '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:pageBreakBefore/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style></w:styles>',
    }
    with zipfile.ZipFile(OUT / "30pages.docx", "w", zipfile.ZIP_DEFLATED) as z:
        for k, v in parts.items():
            z.writestr(zipfile.ZipInfo(k, (2024, 1, 1, 0, 0, 0)), v, zipfile.ZIP_DEFLATED)


ALL = {"basic": basic, "charts": charts, "many_slides": many_slides, "fidelity": fidelity, "animation": animation, "animation_effects": animation_effects, "animation_triggers": animation_triggers, "transitions": transitions, "notes": notes, "comments": comments, "comments_legacy": comments_legacy, "media_embedded": media_embedded, "media_external": media_external, "calc_basic": calc_basic, "calc_special": calc_special, "preserve_parts": preserve_parts, "style_basic": style_basic, "style_fonts": style_fonts, "style_halfpt": style_halfpt, "cond_basic": cond_basic, "cond_unread": cond_unread, "cond_x14": cond_x14, "validation": validation, "print_setup": print_setup, "print_breaks": print_breaks, "mini_xls": mini_xls, "rows5000": rows5000, "freeze_panes": freeze_panes, "sheet_charts": sheet_charts, "pivot_basic": pivot_basic, "chart_edit": chart_edit, "sheet_ops": sheet_ops, "struct_save": struct_save, "hidden_tabs": hidden_tabs, "writer_basic": writer_basic, "writer_layout": writer_layout, "writer_poc": writer_poc, "writer_30pages": writer_30pages}

if __name__ == "__main__":
    import sys

    OUT.mkdir(parents=True, exist_ok=True)
    # 引数で作る見本を選べる（例: animation）。無ければ全部。
    for name in sys.argv[1:] or ALL:
        ALL[name]()
    print("作成:", ", ".join(sorted(p.name for p in OUT.glob("*.pptx"))))
