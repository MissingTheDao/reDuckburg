#!/usr/bin/env python3
"""art.py: draws the program's icon and logo (crates/reduckburg/assets) and the four pictures for a launcher (docs/art), in the manner of our other two games: a gold frame, a dark
ground, a ring like an instrument's and the initials in orange. Behind them turns a whirl in a rim of metal, five arms by the formula in `arm`. Everything is drawn
here; no picture was taken over from anywhere. The letters are outlines of Bowlby One SC and Noto Sans (both SIL Open Font License 1.1), so no font has to go along.

usage: art.py <BowlbyOneSC-Regular.ttf> <NotoSans-Regular.ttf>, then logo.py. Needs fontTools and rsvg-convert."""
import math, os, random, subprocess, sys
from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
FONTS=[TTFont(f) for f in sys.argv[1:3]]
def word(t,size,x,y,mid=False,font=0,apart=0):
    F=FONTS[font]; G=F.getGlyphSet(); C=F.getBestCmap()
    k=size/F['head'].unitsPerEm; w=sum(G[C[ord(c)]].width*k+apart for c in t)-apart; x-=w/2 if mid else 0; out=[]
    for c in t:
        p=SVGPathPen(G); G[C[ord(c)]].draw(TransformPen(p,(k,0,0,-k,x,y))); out.append(p.getCommands()); x+=G[C[ord(c)]].width*k+apart
    return ' '.join(out),w
lin=lambda i,a,b,x2=0,y2=1: f'<linearGradient id="{i}" x1="0" y1="0" x2="{x2}" y2="{y2}"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>'
def defs(a,b,l1,l2): return f'<defs><radialGradient id="bg" cx="50%" cy="42%" r="65%"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></radialGradient>'+lin('gold','#f3c65a','#c8902a')+lin('orange','#ffb347','#f07a1a')+lin('line',l1,l2,1,1)+'<filter id="glow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="5" result="b"/><feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs>'
P=lambda r,a,c=512: (c+r*math.sin(math.radians(a)),c-r*math.cos(math.radians(a)))
mono=lambda s=300: f'<path d="{word("rD",s,512,512+.34*s,True)[0]}" fill="url(#orange)" filter="url(#glow)"/>'
def arm(k,n,r0,r1,turn,width,start=0,taper=1.0):
    """One arm of a whirl of our own: it leaves the middle and runs outward against the clock, `turn` degrees in all; `width`: its share of what one arm has."""
    a=[];b=[]; m=160
    for i in range(m+1):
        t=i/m; r=r0+(r1-r0)*t; mid=start+k*360/n-turn*t**.8; half=180/n*width*(t**taper if taper else 1)
        a.append(P(r,mid-half)); b.append(P(r,mid+half))
    return 'M'+' L'.join('%.1f %.1f'%p for p in a+b[::-1])+' Z'
def fade(i,c,stops,r=400): return f'<radialGradient id="{i}" gradientUnits="userSpaceOnUse" cx="512" cy="512" r="{r}">'+''.join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>' for o,a in stops)+'</radialGradient>'
def portal():
    arms=''.join(f'<path d="{arm(k,5,14,372,560,.5,20,0)}" fill="url(#w)"/>' for k in range(5))
    rim='<circle cx="512" cy="512" r="376" fill="none" stroke="url(#line)" stroke-width="48"/><circle cx="512" cy="512" r="401" fill="none" stroke="#20242c" stroke-width="7"/><circle cx="512" cy="512" r="351" fill="none" stroke="#20242c" stroke-width="9"/>'+''.join('<circle cx="%.1f" cy="%.1f" r="11" fill="#e9edf2" stroke="#4c5360" stroke-width="4"/>'%P(376,15+30*k) for k in range(12))
    return '<defs>'+fade('w','#ffffff',((0,.10),(.42,.14),(.68,.5),(.88,.95)),352)+'</defs><circle cx="512" cy="512" r="352" fill="#07080b"/><clipPath id="c"><circle cx="512" cy="512" r="352"/></clipPath><g clip-path="url(#c)">'+arms+'</g>'+rim


ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
ASSETS, ART = os.path.join(ROOT, 'crates', 'reduckburg', 'assets'), os.path.join(ROOT, 'docs', 'art')
NOTE = '<!-- Drawn by tools/art.py. The letters are outlines of Bowlby One SC and Noto Sans (SIL Open Font License 1.1). -->'
COLOURS = defs('#3a3f4a', '#101218', '#c3cad4', '#6d7683')
TAG = 'NATIVE PORT · BUILT FROM YOUR OWN DISC'


def svg(w, h, body): return f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{NOTE}{COLOURS}{body}</svg>\n'


def wheel(x, y, r, initials=True):
    """The whirl in its rim around a point; `r`: to the outer edge."""
    k = r / 404
    return f'<g transform="translate({x - 512 * k:.1f} {y - 512 * k:.1f}) scale({k:.4f})">{portal()}{mono() if initials else ""}</g>'


def title(x, y, size, mid=False):
    wide = word('reDuckburg', size, 0, 0)[1]
    x -= wide / 2 if mid else 0
    re, w = word('re', size, x, y)
    return f'<g filter="url(#glow)"><path d="{re}" fill="url(#gold)"/><path d="{word("Duckburg", size, x + w, y)[0]}" fill="url(#orange)"/></g>', wide


def tagline(x, y, size, mid=False): return f'<path d="{word(TAG, size, x, y, mid, 1, 1.5)[0]}" fill="#d9dde4" opacity=".85"/>'


def stars(w, h, n, seed):
    some = random.Random(seed)
    return ''.join(f'<circle cx="{some.randint(0, w)}" cy="{some.randint(0, h)}" r="{some.choice((1, 1.5, 2, 2.5))}" fill="{some.choice(("#ffe9b0", "#e4e9f2"))}" opacity="{some.uniform(.3, .8):.2f}"/>' for _ in range(n))


def ground(w, h): return f'<rect width="{w}" height="{h}" fill="url(#bg)"/>'


def write(folder, name, text):
    os.makedirs(folder, exist_ok=True)
    open(os.path.join(folder, name + '.svg'), 'w').write(text)


write(ASSETS, 'icon', svg(1024, 1024, '<rect x="40" y="40" width="944" height="944" rx="190" fill="url(#bg)" stroke="url(#gold)" stroke-width="36"/>' + portal() + mono()))
letters, wide = title(300, 178, 150)
write(ASSETS, 'logo', svg(int(wide + 312), 256, wheel(132, 128, 124) + letters))
# The sizes that the launcher wants, as our other two games have them.
write(ART, 'cover-600x900', svg(600, 900, ground(600, 900) + stars(600, 900, 110, 3) + wheel(300, 330, 236) + title(300, 680, 70, True)[0] + tagline(300, 740, 18, True)))
write(ART, 'header-920x430', svg(920, 430, ground(920, 430) + stars(920, 430, 70, 1) + wheel(205, 215, 165) + title(405, 225, 66)[0] + tagline(409, 275, 16)))
write(ART, 'background-1920x620', svg(1920, 620, ground(1920, 620) + stars(1920, 620, 220, 2) + '<g opacity=".32">' + wheel(1520, 310, 285, False) + '</g>'))
write(ART, 'logo-1120x360', svg(1120, 360, wheel(175, 180, 148) + title(345, 214, 96)[0]))
for name, w, h in (('cover', 600, 900), ('header', 920, 430), ('background', 1920, 620), ('logo', 1120, 360)):
    at = os.path.join(ART, f'{name}-{w}x{h}')
    subprocess.run(['rsvg-convert', '-w', str(w), '-h', str(h), '-o', at + '.png', at + '.svg'], check=True)
