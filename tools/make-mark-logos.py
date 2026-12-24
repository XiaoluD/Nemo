#!/usr/bin/env python3
"""台标二次加工：去文字 → 只留图形 → 统一画布（2026-12-15）

## 为什么去文字

频道卡片/网格里图标右侧本来就有频道名；台标图里再压一行「湖南卫视」是重复信息，
而且文字占了 2/3 宽、图形被挤到只剩十几像素 —— 一列扫下去全是"一条白字"，
认台全靠读字。去掉文字后图形能占满图标位：列表 46px 高（老版 32px 高里图形只占
~16px，大了近 3 倍），网格 56px 高。

## 输入 / 输出

输入  tools/logo-src/*.png   原始台标（61 张：fanmingming 系 58 + 2026-12-23 地方 3）
输出  web/logo/tv/<名>.png   原色图形（深色主题：白 + 品牌色）
      web/logo/ink/<名>.png  浅色主题：**全彩墨化** —— 白/浅灰 → INK #181A1F，
                             品牌色（橙/蓝/红/绿…）原样保留。
                             老版 ink 只保留红色，浙江的蓝、湖南的橙全被压成墨色，
                             浅色下整列灰黑、品牌辨识度掉光（用户 2026-12-15 反馈）。
                             例外（WHITE_KEEP）：浙江 / 东方卫视的图形是「彩色外圈 +
                             白色内心」，中心白转黑很难看（候选页 v5 用户拍板）→ 这两台
                             ink 保留中心白，只把白→彩色 的过渡按品牌色重建。

## 裁切规则（逐台核定过，改素材前先看这里）

  · 卫视默认走「连通域筛选」：白字笔画是独立连通域、且不含彩色像素 → 丢掉；
    含彩色像素的连通域 = 图形 → 保留。内蒙古/新疆/西藏是上下排（图形在上、
    白字在下），同一规则自动裁掉。
  · 吉林 / 山西：图形本身就是白色，colored 规则会把图形连同文字一起丢 → 按列空隙
    切（RECT 表）。
  · 陕西：白字与图形白边粘成一个连通域；北京卫视：红底块 + 白字整块一个连通域
    → 按列切（RECT 表）。
  · 广西卫视：台名文字带彩色（彩色筛选失效）→ 只保留最大连通域（图形）。
  · 卫视：按连通域筛选（见上）；吉林/山西/陕西/北京/广西走专用规则（见 RECT / KEEP_LARGEST）。
  · 央视频（CCTV1..17 / CCTV4K / CCTV5+ / CGTN / CETV1）+ 2026-12-15 补齐的 3 个剧场台与
    国学频道：**保持官方原版整幅** —— 不裁切、不缩放，带下部频道名标识（用户 2026-12-15 二改：
    「cctv图标…你做了裁剪，图标没有下标识。保持原版即可」）。上一版对 CCTV 做过 y<185 行切
    去「综合/体育」那行字，结果把标识也切没了，已撤销。

## 画布

  · 卫视：图形 bbox 等比缩到最长边 224 → 居中放进 256×256 透明画布（四周留白 16）。
  · 央视频 / 3 剧场 / 国学频道：**原图尺寸原样**（640×320 / 512×137 / 300×180），不缩不放。
    CSS 里 `.chan img` 用 contain + height 约束，比例由台标自己决定，不要在这里改比例。

用法：python3 tools/make-mark-logos.py [--check]
  --check 只打印每台保留/丢弃了哪些连通域，不写文件（改规则后复核用）
"""
import os
import shutil
import sys
from collections import deque

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SRC = os.path.join(HERE, 'logo-src')
OUT_TV = os.path.join(ROOT, 'web/logo/tv')
OUT_INK = os.path.join(ROOT, 'web/logo/ink')

INK = (0x18, 0x1A, 0x1F)

# 按列/行矩形切：(x0, x1, y0, y1)，None = 原图边界；半开区间
RECT = {
    '吉林卫视': (0, 136, None, None),  # 图形纯白，只认列空隙（136..148）
    '山西卫视': (0, 133, None, None),  # 图形纯白，空隙 133..135
    '陕西卫视': (0, 108, None, None),  # 白字与图形白边粘连；x≥108 全是白字
    '北京卫视': (0, 134, None, None),  # 整块一个连通域：x 5..133 是红底+BRTV 图形，之后是白字
    # 2026-12-23 补：延边卫视的白字「延边卫视」本身带蓝色（彩色占比≈1.00），连通域的
    # 「白字不含彩色」规则失效；图形在上（y 8..129）、文字在下（y 138..188），按行切。
    '延边卫视': (None, None, 0, 134),
}
# 只留最大连通域（文字带彩色，彩色筛选无效）
KEEP_LARGEST = {'广西卫视'}
# 整个透明台标都是白色图形（连通域不含彩色 → 彩色筛选会把图形丢掉），原样保留整幅再收 bbox
KEEP_WHOLE = {'浙江钱江都市'}

# 官方原版整幅（不裁切、不缩放）：央视频 21 个 + 3 个剧场台 + 国学频道。
# 判定按前缀/名单，与 ink.js 的 BUNDLED 是同一批（卫视走下面的图形规则）。
CCTV_PREFIX = 'CCTV'
ORIGINAL_EXTRA = {'CGTN', 'CETV1', '国学频道'}

# 2026-12-23 新增内置频道（地方台）：
#   · SQUARE_TILE：自带不透明底色的官方方形/矩形图（地方台白底或蓝底
#     的整幅台标），不裁不改色，直接放进 256×256 透明画布居中（最长边 224 或原比例缩放）。
#   · 广州综合 / 浙江国际：fanmingming 透明底「彩色图形 + 白字」横向组合标
#     （2026-12-23 晚新补，同卫视），走默认连通域去文字规则。
#   （海外 ABC News Live / BFM TV 已于当晚上线后撤下：国内直连带宽不足，台标同步移除。）
SQUARE_TILE = {'赤峰新闻综合', '荆门新闻综合', '兰州新闻综合',
               '宜昌三峡综合', '宜昌三峡文旅生活', '兰州文旅',
               # 2026-12-24 再补 7 个地方/城市台：官方整幅图（白底/深底不透明）
               '浙江经视', '天津滨海新闻综合', '广安公共', '邯郸新闻综合',
               '邯郸公共频道', '邯郸科技教育', '天门综合'}
NEW_FULL = SQUARE_TILE

SQ_CANVAS = 256
SQ_CONTENT = 224


def label(mask, colored):
    """8 连通标号，返回 [(cnt, ccol, x0, x1, y0, y1, id)] 与标号图。"""
    h, w = len(mask), len(mask[0])
    lab = [[0] * w for _ in range(h)]
    comps = []
    cur = 0
    for sy in range(h):
        row = mask[sy]
        for sx in range(w):
            if not row[sx] or lab[sy][sx]:
                continue
            cur += 1
            q = deque([(sy, sx)])
            lab[sy][sx] = cur
            cnt = ccol = 0
            x0 = x1 = sx
            y0 = y1 = sy
            while q:
                y, x = q.popleft()
                cnt += 1
                if colored[y][x]:
                    ccol += 1
                if x < x0:
                    x0 = x
                if x > x1:
                    x1 = x
                if y < y0:
                    y0 = y
                if y > y1:
                    y1 = y
                for dy in (-1, 0, 1):
                    ny = y + dy
                    if ny < 0 or ny >= h:
                        continue
                    for dx in (-1, 0, 1):
                        nx = x + dx
                        if nx < 0 or nx >= w:
                            continue
                        if mask[ny][nx] and not lab[ny][nx]:
                            lab[ny][nx] = cur
                            q.append((ny, nx))
            comps.append((cnt, ccol, x0, x1, y0, y1, cur))
    return lab, comps


def to_rgba_arrays(im):
    a = im.convert('RGBA')
    w, h = a.size
    px = a.load()
    alpha = [[px[x, y][3] for x in range(w)] for y in range(h)]
    colored = [[False] * w for _ in range(h)]
    for y in range(h):
        for x in range(w):
            r, g, b, al = px[x, y]
            if al > 20:
                mx = max(r, g, b)
                mn = min(r, g, b)
                colored[y][x] = (mx - mn) > 50
    return a, alpha, colored


def keep_mask_components(im, name, check=False):
    """卫视：按连通域筛选，返回只含图形像素的 RGBA 图（同尺寸）。"""
    a, alpha, colored = to_rgba_arrays(im)
    w, h = a.size
    mask = [[alpha[y][x] > 25 for x in range(w)] for y in range(h)]
    lab, comps = label(mask, colored)
    comps = [c for c in comps if c[0] >= 12]
    keep = set()
    if name in KEEP_LARGEST:
        big = max(comps, key=lambda c: c[0])
        keep.add(big[6])
        if check:
            print(f'    [最大连通域] 留 area={big[0]}')
    else:
        for cnt, ccol, x0, x1, y0, y1, cid in comps:
            ratio = ccol / cnt
            # 白字：不含彩色像素（ratio≈0）→ 丢；图形（彩色占比高）→ 留
            # 带一小撮彩色的白字残片（抗锯齿）不算：阈值 6%
            if ratio >= 0.06:
                keep.add(cid)
            if check:
                print(f'    area={cnt:5d} ccol={ccol:5d} ratio={ratio:.2f} '
                      f'x={x0}..{x1} y={y0}..{y1} -> {"留" if ratio >= 0.06 else "丢"}')
    out = Image.new('RGBA', (w, h), (0, 0, 0, 0))
    src = a.load()
    dst = out.load()
    for y in range(h):
        for x in range(w):
            if lab[y][x] in keep:
                dst[x, y] = src[x, y]
    return out


def is_original(name):
    """官方原版整幅：央视频组（CCTV* / CGTN / CETV1）+ 国学频道。"""
    return name.startswith(CCTV_PREFIX) or name in ORIGINAL_EXTRA


def extract(im, name, check=False):
    """把名字对应的图形像素取出来（同尺寸 RGBA，未裁 bbox）。"""
    w, h = im.size
    if is_original(name):
        # 原版整幅：不做任何裁切（带下部频道名标识）
        if check:
            print('    [原版整幅]')
        return im.copy()
    if name in KEEP_WHOLE:
        if check:
            print('    [整幅保留]')
        return im.copy()
    if name in RECT:
        x0, x1, y0, y1 = RECT[name]
        box = (x0 if x0 is not None else 0,
               y0 if y0 is not None else 0,
               x1 if x1 is not None else w,
               y1 if y1 is not None else h)
        if check:
            print(f'    [rect] {box}')
        return im.crop(box)
    return keep_mask_components(im, name, check)


def trim_alpha(im, th=16):
    """按 alpha 收 bbox。"""
    a = im.split()[3]
    bbox = a.point(lambda v: 255 if v > th else 0).getbbox()
    return im.crop(bbox) if bbox else im


def fit_square(im):
    """图形 bbox → 最长边 224 → 居中 256×256 透明画布。"""
    w, h = im.size
    scale = SQ_CONTENT / max(w, h)
    nw = max(1, round(w * scale))
    nh = max(1, round(h * scale))
    r = im.resize((nw, nh), Image.Resampling.LANCZOS)
    canvas = Image.new('RGBA', (SQ_CANVAS, SQ_CANVAS), (0, 0, 0, 0))
    canvas.paste(r, ((SQ_CANVAS - nw) // 2, (SQ_CANVAS - nh) // 2))
    return canvas


# 保留中心白的台（2026-12-15 二改）：图形是彩色外圈 + 白内心，ink 不能把中心白转黑
WHITE_KEEP = {'浙江卫视', '东方卫视'}


def brand_of(im):
    """品牌色 = 高饱和像素按 alpha 加权平均（与 ink 保留的品牌色同一口径）。"""
    px = im.load()
    w, h = im.size
    tr = tg = tb = tw = 0
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a < 64:
                continue
            mx = max(r, g, b)
            mn = min(r, g, b)
            if mx and (mx - mn) / mx > 0.35 and mx > 40:
                tr += r * a
                tg += g * a
                tb += b * a
                tw += a
    if tw == 0:
        return INK
    return (tr // tw, tg // tw, tb // tw)


def to_color_ink_keep(im, brand):
    """全彩墨化 · 中心白保留版（浙江 / 东方专用）。

    用白度 t = min(r,g,b)/255 把基色向白过渡：
      · 彩色像素（sat >= 0.30）→ 原样保留（浙江蓝 / 东方红）
      · 浅色像素（sat < 0.30）→ 品牌色按 t 向白过渡
        （中心白 t=1 → 纯白；彩色→白的抗锯齿过渡也平滑，不会出现一圈黑边）
    """
    a = im.convert('RGBA')
    px = a.load()
    w, h = a.size
    for y in range(h):
        for x in range(w):
            r, g, b, al = px[x, y]
            if al == 0:
                continue
            mx = max(r, g, b)
            mn = min(r, g, b)
            sat = (mx - mn) / mx if mx else 0.0
            t = mn / 255.0
            if sat >= 0.30:
                col = (r, g, b)
            else:
                col = tuple(round(brand[i] + (255 - brand[i]) * t) for i in range(3))
            px[x, y] = col + (al,)
    return a


def to_color_ink(im):
    """全彩墨化：白/浅灰（低饱和高亮）→ INK；品牌色（饱和度高）原样保留；alpha 不动。"""
    a = im.convert('RGBA')
    px = a.load()
    w, h = a.size
    for y in range(h):
        for x in range(w):
            r, g, b, al = px[x, y]
            if al == 0:
                continue
            mx = max(r, g, b)
            mn = min(r, g, b)
            sat = (mx - mn) / mx if mx else 0.0
            # 低饱和 + 够亮 = 白/浅灰 → 墨；带色相的品牌色 / 深色保持
            if mx > 130 and sat < 0.30:
                px[x, y] = (INK[0], INK[1], INK[2], al)
    return a


def main():
    check = '--check' in sys.argv
    names = sorted(f[:-4] for f in os.listdir(SRC) if f.lower().endswith('.png'))
    if not check:
        os.makedirs(OUT_TV, exist_ok=True)
        os.makedirs(OUT_INK, exist_ok=True)
    for name in names:
        im = Image.open(os.path.join(SRC, name + '.png')).convert('RGBA')
        if check:
            print(f'== {name} {im.size}')
        if name in NEW_FULL:
            # 地方台：不裁内容，自带底色的整幅图 → 直接居中放进 256 方形画布（两版同图）。
            tv = ink = fit_square(im)
            if check:
                print(f'    [地方台整幅] -> {tv.size}')
            else:
                tv.save(os.path.join(OUT_TV, name + '.png'), optimize=True)
                ink.save(os.path.join(OUT_INK, name + '.png'), optimize=True)
            continue
        if is_original(name):
            # 原版整幅：**原文件逐字节拷过去**（尺寸/构图/配色一律不动；CCTV 640×320、
            # CGTN 512×137、CETV1 300×180、国学频道 300×180），只做浅色版：
            # 白 → 墨、品牌色（红/橙…）保留。这样 tv/ 下的文件 md5 与 logo-src 官方原图一致。
            ink = to_color_ink(im)
            if check:
                print(f'    [原版整幅] -> {im.size}')
            else:
                shutil.copyfile(os.path.join(SRC, name + '.png'), os.path.join(OUT_TV, name + '.png'))
                ink.save(os.path.join(OUT_INK, name + '.png'), optimize=True)
            continue
        art = trim_alpha(extract(im, name, check))
        out = fit_square(art)
        if name in WHITE_KEEP:
            ink = to_color_ink_keep(out, brand_of(out))
        else:
            ink = to_color_ink(out)
        if check:
            print(f'    -> {out.size}')
        else:
            out.save(os.path.join(OUT_TV, name + '.png'), optimize=True)
            ink.save(os.path.join(OUT_INK, name + '.png'), optimize=True)
    if not check:
        print(f'{len(names)} 个：tv + ink 已生成')


if __name__ == '__main__':
    main()
