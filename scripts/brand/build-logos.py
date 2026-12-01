"""Draws the Kibiina logo kit. See brand/README.md."""
import math, os
from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
import sys, subprocess
# usage: python3 scripts/brand/build-logos.py path/to/ClearSans-Bold.(ttf|woff2)
HERE=os.path.dirname(os.path.abspath(__file__))
ROOT=os.path.abspath(os.path.join(HERE,"..",".."))
OUT=os.path.join(ROOT,"brand","logo")+os.sep
PNG=os.path.join(ROOT,"brand","png")+os.sep
os.makedirs(OUT,exist_ok=True); os.makedirs(PNG,exist_ok=True)
B="#00ADEE"; G="#22FF37"; CH="#231F20"
font=TTFont(sys.argv[1])
font.flavor=None; gs=font.getGlyphSet(); cmap=font.getBestCmap(); hmtx=font['hmtx']
upm=font['head'].unitsPerEm
def pt(cx,cy,r,deg):
    a=math.radians(deg); return cx+r*math.cos(a), cy+r*math.sin(a)
SEATS=[(-90,B),(-18,B),(54,G),(126,G),(198,B)]
def mark(ox=0,oy=0,s=1.0,centre="#FFFFFF",blue=B,green=G,mono=None,dim=()):
    o=[]
    for i,(ang,col) in enumerate(SEATS):
        x,y=pt(50,50,31,ang)
        c=mono or (blue if col==B else green)
        op=' opacity=".35"' if i in dim else ''
        o.append(f'<circle cx="{ox+x*s:.2f}" cy="{oy+y*s:.2f}" r="{12*s:.2f}" fill="{c}"{op}/>')
    o.append(f'<circle cx="{ox+50*s:.2f}" cy="{oy+50*s:.2f}" r="{7*s:.2f}" fill="{mono or centre}"/>')
    return "".join(o)
def word(text,size,x,baseline,fill):
    sc=size/upm; cur=0; d=[]
    for ch in text:
        g=cmap[ord(ch)]; pen=SVGPathPen(gs)
        tp=TransformPen(pen,(sc,0,0,-sc,x+cur*sc,baseline))
        gs[g].draw(tp); d.append(pen.getCommands()); cur+=hmtx[g][0]
    return f'<path d="{" ".join(d)}" fill="{fill}"/>', cur*sc
xh=font['OS/2'].sxHeight
def svg(w,h,body,bg=None,title="Kibiina"):
    r=f'<rect width="{w}" height="{h}" fill="{bg}"/>' if bg else ''
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="{title}"><title>{title}</title>{r}{body}</svg>\n'
def w(name,content): open(OUT+name,"w").write(content)
variants={"color-on-dark":dict(centre="#FFFFFF",txt="#FFFFFF"),"color-on-light":dict(centre="#000000",txt="#000000"),
          "mono-white":dict(mono="#FFFFFF",txt="#FFFFFF"),"mono-black":dict(mono="#000000",txt="#000000")}
# icon only: 100x100 with clear padding built into viewBox 0 0 100 100 (mark spans ~ 7..93)
for n,v in variants.items():
    w(f"kibiina-icon-{n}.svg",svg(100,100,mark(centre=v.get("centre","#fff"),mono=v.get("mono"))))
# horizontal lockup
fs=64*1.0; mk=100  # mark 100 units tall, font size such that x-height ~ 0.5 of mark
FS=70
for n,v in variants.items():
    gap=20
    base=50+ (xh*FS/upm)/2
    wp,adv=word("kibiina",FS,100+gap,base,v["txt"])
    W=int(100+gap+adv+4)
    w(f"kibiina-horizontal-{n}.svg",svg(W,100,mark(centre=v.get("centre","#fff"),mono=v.get("mono"))+wp))
# vertical lockup
for n,v in variants.items():
    FSv=58; _,adv=word("kibiina",FSv,0,0,"#000")
    W=int(max(adv,100)+40); H=int(100+22+FSv*0.78+8)
    x0=(W-adv)/2
    wp,_=word("kibiina",FSv,x0,100+22+FSv*0.60,v["txt"])
    w(f"kibiina-vertical-{n}.svg",svg(W,H,mark(ox=(W-100)/2,centre=v.get("centre","#fff"),mono=v.get("mono"))+wp))
# app icon (rounded tile), maskable (full bleed, mark in 62% safe zone), favicon
w("kibiina-app-icon.svg",svg(512,512,f'<rect width="512" height="512" rx="112" fill="{CH}"/>'+mark(ox=76,oy=76,s=3.6),title="Kibiina app icon"))
w("kibiina-app-icon-maskable.svg",svg(512,512,mark(ox=106,oy=106,s=3.0),bg=CH,title="Kibiina app icon"))
w("kibiina-favicon.svg",svg(64,64,f'<rect width="64" height="64" rx="14" fill="{CH}"/>'+mark(ox=6,oy=6,s=0.52),title="Kibiina"))
# health states preview sheet (not shipped as logo): all fresh, 1 stale, 2 stale
sheet=[]
for i,dim in enumerate([(),(2,),(2,3)]):
    sheet.append(mark(ox=20+i*130,oy=10,s=1.0,dim=dim))
w("kibiina-health-states.svg",svg(420,120,"".join(sheet),bg=CH,title="Health states"))
# og image
FSo=110; _,adv=word("kibiina",FSo,0,0,"#000")
og_body=mark(ox=(1200-200)/2,oy=110,s=2.0)+word("kibiina",FSo,(1200-adv)/2,420+FSo*0.38,"#FFFFFF")[0]
w("kibiina-og.svg",svg(1200,630,og_body,bg=CH))
def png(src,dst,w,h=None):
    cmd=["rsvg-convert","-w",str(w)]+(["-h",str(h)] if h else [])+[OUT+src,"-o",PNG+dst]
    subprocess.run(cmd,check=True)
for sz in (16,32,48,180,192,512): png("kibiina-app-icon.svg",f"icon-{sz}.png",sz,sz)
png("kibiina-app-icon-maskable.svg","icon-512-maskable.png",512,512)
png("kibiina-og.svg","kibiina-og.png",1200,630)
print("svg and png ok")
