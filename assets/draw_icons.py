#!/usr/bin/env python3
"""Draws Yank's icons: a black lens with a coloured core and a flare.

Not part of the build, only for changing the icons. Needs: pip install
cairocffi pillow (and the Cairo library). Writes next to this file:
  recording / stopped   tray icon, green / red
  waiting               tray icon, violet: waiting for a listed program
  yank                  yank.exe itself, violet
To recolour one, change its line in PAL (highlight, middle, dark edge, glow).
"""
import io, math, os, struct

import cairocffi as c
from PIL import Image
PAL={'recording':dict(hi=(.72,1,.62),mid=(.13,.86,.30),lo=(.01,.36,.12),glow=(.2,1,.4)),
     'stopped':dict(hi=(1,.74,.62),mid=(.96,.14,.13),lo=(.42,.0,.03),glow=(1,.25,.2)),
     'yank':dict(hi=(.90,.74,1),mid=(.56,.22,.96),lo=(.17,.03,.40),glow=(.62,.3,1))}
PAL['waiting']=PAL['yank']
def rad(x,y,r,stops,fx=None,fy=None):
    g=c.RadialGradient(fx if fx is not None else x,fy if fy is not None else y,0,x,y,r)
    for o,col in stops: g.add_color_stop_rgba(o,*col)
    return g
def streak(k,x,y,L,w,ang,a,col=(1,1,1)):
    k.save();k.translate(x,y);k.rotate(ang)
    g=c.RadialGradient(0,0,0,0,0,L)
    for o,f in((0,1),(.25,.55),(1,0)): g.add_color_stop_rgba(o,*col,a*f)
    k.move_to(-L,0);k.curve_to(-L*.25,-w*.35,-w*.6,-w,0,-w);k.curve_to(w*.6,-w,L*.25,-w*.35,L,0)
    k.curve_to(L*.25,w*.35,w*.6,w,0,w);k.curve_to(-w*.6,w,-L*.25,w*.35,-L,0)
    k.set_source(g);k.fill();k.restore()
def draw(n,p):
    s=c.ImageSurface(c.FORMAT_ARGB32,n,n);k=c.Context(s);k.scale(n,n)
    small=n<=24; mid=n<=48
    P=1/n
    R=.5-(.25*P if small else .012)
    # black body, thin light rim so it survives a dark taskbar
    k.arc(.5,.5,R,0,7);k.set_source(rad(.5,.5,R,[(0,(.10,.10,.12,1)),(.8,(.035,.035,.045,1)),(1,(.0,.0,.0,1))]));k.fill()
    rw=(.8*P if small else max(.9*P,.018))
    k.arc(.5,.5,R-rw/2,0,7);k.set_line_width(rw)
    g=c.LinearGradient(.2,0,.8,1);a=.62 if small else .75
    g.add_color_stop_rgba(0,.80,.83,.90,a);g.add_color_stop_rgba(.5,.42,.44,.50,a*.8);g.add_color_stop_rgba(1,.30,.32,.38,a)
    k.set_source(g);k.stroke()
    r=.275 if n==16 else .28 if small else (.29 if mid else .27)
    # glow into the black
    k.arc(.5,.5,R-rw,0,7);k.set_source(rad(.5,.5,R,[(0,(*p['glow'],.5)),(r/R,(*p['glow'],.26 if small else .34)),((r+(R-r)*.5)/R,(*p['glow'],.05)),(1,(*p['glow'],0))]));k.fill()
    if not small:
        k.arc(.5,.5,r+.028,0,7);k.set_source_rgba(0,0,0,.8);k.fill()
    # lens
    k.arc(.5,.5,r,0,7);k.set_source(rad(.5,.5,r*1.02,[(0,(*p['hi'],1)),(.42,(*p['mid'],1)),(1,(*(p['mid'] if small else p['lo']),1))],.44,.42));k.fill()
    if n>=32:
        k.save();k.arc(.5,.5,r,0,7);k.clip()
        k.arc(.5,.5+r*1.05,r*1.0,0,7);k.set_source(rad(.5,.5+r*1.05,r,[(0,(*p['hi'],.55)),(1,(*p['hi'],0))]));k.fill();k.restore()
    # flare, clipped to the disc
    k.save();k.arc(.5,.5,R,0,7);k.clip();k.set_operator(c.OPERATOR_OVER)
    fx,fy=(.39,.37) if not small else (.40,.38)
    if small:
        streak(k,fx,fy,.36,.9*P*.62,0,.8);streak(k,fx,fy,.33,.9*P*.62,math.pi/2,.8)
        k.arc(fx,fy,1.75*P,0,7);k.set_source(rad(fx,fy,1.75*P,[(0,(1,1,1,1)),(.4,(1,1,1,.85)),(1,(1,1,1,0))]));k.fill()
    else:
        streak(k,fx,fy,.46,.020,-.10,.95);streak(k,fx,fy,.36,.017,math.pi/2-.10,.85)
        for an in(math.pi/4-.1,-math.pi/4-.1): streak(k,fx,fy,.20,.012,an,.6)
        k.arc(fx,fy,.17,0,7);k.set_source(rad(fx,fy,.17,[(0,(1,1,1,1)),(.22,(1,1,1,.92)),(.45,(*p['hi'],.45)),(1,(*p['hi'],0))]));k.fill()
        # ghosts along the line through the centre
        dx,dy=.5-fx,.5-fy
        for t,gr,al in((1.75,.030,.40),(2.35,.052,.26),(3.0,.024,.42)) if n>=40 else ((2.3,.05,.32),):
            x,y=fx+dx*t,fy+dy*t
            k.arc(x,y,gr,0,7);k.set_source(rad(x,y,gr,[(0,(1,1,1,al*.45)),(.75,(1,1,1,al*.7)),(1,(1,1,1,al))]));k.fill()
        if n>=64:
            k.arc(.5,.5,.40,.55,1.35);k.set_line_width(.012);k.set_source_rgba(*p['hi'],.35);k.stroke()
    k.restore();s.flush()
    b=bytes(s.get_data());im=Image.frombuffer('RGBa',(n,n),b,'raw','BGRa',s.get_stride(),1).copy()
    return im.convert('RGBA')

def ico(path,ims):
    """.ico with plain bitmaps, except 256 px as PNG (what Windows expects)."""
    blobs=[]
    for n,im in ims:
        b=io.BytesIO()
        if n>=256: im.save(b,format='PNG',optimize=True); blobs.append(b.getvalue()); continue
        im.save(b,format='ICO',bitmap_format='bmp',sizes=[(n,n)]); blobs.append(b.getvalue()[22:])
    at=6+16*len(blobs)
    with open(path,'wb') as f:
        f.write(struct.pack('<HHH',0,1,len(blobs)))
        for (n,_),b in zip(ims,blobs):
            f.write(struct.pack('<BBBBHHII',n%256,n%256,0,0,1,32,len(b),at)); at+=len(b)
        for b in blobs: f.write(b)

TRAY=[16,20,24,28,32,40,48,64]
EXE=[16,20,24,32,40,48,64,96,128,256]
if __name__=='__main__':
    here=os.path.dirname(os.path.abspath(__file__))
    for name,p in PAL.items():
        ico(os.path.join(here,name+'.ico'),[(n,draw(n,p)) for n in (EXE if name=='yank' else TRAY)])
        draw(256,p).save(os.path.join(here,name+'.png'))
