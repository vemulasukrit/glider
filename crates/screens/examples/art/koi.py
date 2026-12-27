"""Writes koi.svg: the sort of picture a model would hand to Glider."""
import math, random, sys
random.seed(4)
out=[]
def add(s): out.append(s)
def smooth(p,closed=False):
    n=len(p); d=f"M{p[0][0]:.1f} {p[0][1]:.1f}"
    g=lambda i:p[i%n] if closed else p[max(0,min(n-1,i))]
    for i in range(n if closed else n-1):
        a,b,c,e=g(i-1),g(i),g(i+1),g(i+2)
        d+=f"C{b[0]+(c[0]-a[0])/6:.1f} {b[1]+(c[1]-a[1])/6:.1f} {c[0]-(e[0]-b[0])/6:.1f} {c[1]-(e[1]-b[1])/6:.1f} {c[0]:.1f} {c[1]:.1f}"
    return d+("Z" if closed else "")
def spine(p,m=60):
    q=[];n=len(p)
    for k in range(m+1):
        t=k/m*(n-1);i=min(int(t),n-2);u=t-i
        a,b,c,e=p[max(i-1,0)],p[i],p[i+1],p[min(i+2,n-1)]
        q.append(tuple(.5*(2*b[j]+(c[j]-a[j])*u+(2*a[j]-5*b[j]+4*c[j]-e[j])*u*u+(3*b[j]-a[j]-3*c[j]+e[j])*u**3) for j in(0,1)))
    return q
class Fish:
    def __init__(s,pts,w):
        s.c=spine(pts);s.w=w
    def at(s,t,v):
        """t: 0 nose .. 1 tail root, v: -1..1 across"""
        i=max(0,min(59,int(t*60)));u=t*60-i
        a,b=s.c[i],s.c[i+1];x,y=a[0]+(b[0]-a[0])*u,a[1]+(b[1]-a[1])*u
        L=math.hypot(b[0]-a[0],b[1]-a[1]);nx,ny=-(b[1]-a[1])/L,(b[0]-a[0])/L
        h=s.half(t);return x+nx*h*v,y+ny*h*v
    def half(s,t):
        k=[(0,.18),(.04,.42),(.10,.66),(.2,.90),(.34,1),(.5,.90),(.68,.62),(.85,.34),(1,.20)]
        for (a,x),(b,y) in zip(k,k[1:]):
            if t<=b:
                u=(t-a)/(b-a);u=u*u*(3-2*u);return s.w*(x+(y-x)*u)
        return s.w*.2
    def draw(s,n,patches,pal):
        dark,mid,lite=pal
        # soft shadow in the water
        body=[s.at(t/24,1) for t in range(25)]+[s.at(t/24,-1) for t in range(24,-1,-1)]
        add(f'<path d="{smooth([(x+16,y+26) for x,y in body],True)}" fill="#0b3a44" opacity=".20"/>')
        # tail: two long veils
        (x0,y0),(x1,y1)=s.c[52],s.c[60];a=math.atan2(y1-y0,x1-x0)
        for sd in(-1,1):
            L=s.w*2.7;P=lambda r,o:(x1+math.cos(a+o)*r*L,y1+math.sin(a+o)*r*L)
            veil=[P(-.12,0),P(.3,.30*sd),P(.68,.44*sd),P(1.0,.40*sd),P(.93,.27*sd),P(.84,.20*sd),P(.62,.10*sd),P(.42,.03*sd)]
            add(f'<path d="{smooth(veil,True)}" fill="url(#fin{n})" stroke="{dark}" stroke-width="1.6" stroke-opacity=".75"/>')
            for r in range(6):
                o=(.08+.055*r)*sd
                add(f'<path d="{smooth([P(.04,o*.2),P(.36,o*.82),P(.66+.03*r,o*1.02)])}" fill="none" stroke="{dark}" stroke-width="1" stroke-opacity=".45"/>')
        # side fins
        for t,L,sd in((.24,1.75,1),(.24,1.75,-1),(.60,.85,1),(.60,.85,-1)):
            bx,by=s.at(t,.86*sd);i=int(t*60);a=math.atan2(s.c[i+1][1]-s.c[i][1],s.c[i+1][0]-s.c[i][0])
            P=lambda r,o:(bx+math.cos(a+o*sd)*r*L*s.w,by+math.sin(a+o*sd)*r*L*s.w)
            fan=[P(0,0),P(.45,1.32),P(.86,1.18),P(1.0,.94),P(.95,.68),P(.78,.44),P(.46,.26),P(.2,.05)]
            add(f'<path d="{smooth(fan,True)}" fill="url(#fin{n})" stroke="{dark}" stroke-width="1.6" stroke-opacity=".8"/>')
            for r in range(6):
                o=.44+.145*r
                add(f'<path d="{smooth([P(.10,.7),P(.48,o),P(.84-.02*abs(r-3),o*.98)])}" fill="none" stroke="{dark}" stroke-width=".9" stroke-opacity=".45"/>')
        add(f'<path d="{smooth(body,True)}" fill="url(#body{n})"/>')
        # colour patches with wandering edges
        for t0,t1,v0,v1 in patches:
            m=9;p=[]
            for k in range(m):p.append(s.at(t0+(t1-t0)*k/(m-1),v0+random.uniform(-.12,.12)))
            for k in range(m-1,-1,-1):p.append(s.at(t0+(t1-t0)*k/(m-1),v1+random.uniform(-.14,.14)))
            add(f'<path d="{smooth(p,True)}" fill="url(#red{n})"/>')
        # scales
        d=""
        for r in range(17):
            t=.25+r*.040
            m=5
            for c in range(-m,m+1):
                v=(c+(.5 if r%2 else 0))/(m+.2)
                if abs(v)>.86:continue
                p=[s.at(t-.012,v-.10),s.at(t+.016,v-.065),s.at(t+.026,v),s.at(t+.016,v+.065),s.at(t-.012,v+.10)]
                d+=smooth(p)
        add(f'<path d="{d}" fill="none" stroke="{dark}" stroke-width=".9" stroke-opacity=".34"/>')
        # light along the back, dorsal fin
        add(f'<path d="{smooth([s.at(.10+.08*k,-.34) for k in range(9)])}" fill="none" stroke="#fff" stroke-width="{s.w*.16:.1f}" stroke-opacity=".30" stroke-linecap="round"/>')
        dor=[s.at(.34,0),s.at(.42,-.22),s.at(.54,-.34),s.at(.68,-.30),s.at(.62,-.06),s.at(.5,.02)]
        add(f'<path d="{smooth(dor,True)}" fill="url(#fin{n})" stroke="{dark}" stroke-width="1.4"/>')
        for k in range(5):
            t=.40+.05*k;add(f'<path d="{smooth([s.at(t,0),s.at(t+.03,-.14),s.at(t+.05,-.27)])}" fill="none" stroke="{dark}" stroke-width=".9" stroke-opacity=".6"/>')
        # outline, cheeks, eyes, barbels
        add(f'<path d="{smooth([s.at(t/24,1) for t in range(25)])}" fill="none" stroke="{dark}" stroke-width="2.6"/>')
        add(f'<path d="{smooth([s.at(t/24,-1) for t in range(25)])}" fill="none" stroke="{dark}" stroke-width="2.6"/>')
        add(f'<path d="{smooth([s.at(.0,1),s.at(-.0,.4),s.at(0,-.4),s.at(0,-1)])}" fill="none" stroke="{dark}" stroke-width="2.4"/>')
        for sd in(-1,1):
            add(f'<path d="{smooth([s.at(.21,.30*sd),s.at(.235,.55*sd),s.at(.21,.80*sd),s.at(.17,.97*sd)])}" fill="none" stroke="{dark}" stroke-width="1.6" stroke-opacity=".7"/>')
            x,y=s.at(.095,.74*sd);e=s.w*.115
            add(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{e:.1f}" fill="#13161b"/><circle cx="{x-e*.3:.1f}" cy="{y-e*.35:.1f}" r="{e*.34:.1f}" fill="#fff"/>')
            a,b=s.at(.015,.8*sd);x0,y0=s.c[0];x1,y1=s.c[3];u=math.atan2(y0-y1,x0-x1)
            q=[(a,b),(a+math.cos(u+.7*sd*-1)*s.w*.30,b+math.sin(u+.7*sd*-1)*s.w*.30),(a+math.cos(u+1.3*sd*-1)*s.w*.52,b+math.sin(u+1.3*sd*-1)*s.w*.52)]
            add(f'<path d="{smooth(q)}" fill="none" stroke="{dark}" stroke-width="1.8"/>')
def grad(i,stops,box=None):
    s=''.join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>' for o,c,a in stops)
    return f'<linearGradient id="{i}" x1="0" y1="0" x2="1" y2="1">{s}</linearGradient>'
add('<defs>'+grad('body1',[(0,'#fffdf7',1),(.55,'#fbeedd',1),(1,'#e6cdb8',1)])+grad('red1',[(0,'#ff7a3c',1),(1,'#d8321a',1)])+grad('fin1',[(0,'#fff6ea',.95),(1,'#ff9d6b',.42)])
 +grad('body2',[(0,'#ffc65c',1),(.6,'#f59a2c',1),(1,'#c9661a',1)])+grad('red2',[(0,'#fff6e2',1),(1,'#ffe2b0',1)])+grad('fin2',[(0,'#ffe0a0',.95),(1,'#f59a2c',.40)])
 +'<radialGradient id="pad" cx=".4" cy=".35" r=".8"><stop offset="0" stop-color="#8fd08a"/><stop offset=".6" stop-color="#3f9a66"/><stop offset="1" stop-color="#1d6350"/></radialGradient>'
 +'<radialGradient id="petal" cx=".5" cy="1" r="1"><stop offset="0" stop-color="#ffe3ea"/><stop offset="1" stop-color="#f28fae"/></radialGradient></defs>')
# rings on the water, only lines
for cx,cy,rs in((612,250,(34,58,88)),(205,590,(30,54,82))):
    for r in rs:
        a0=random.uniform(0,6);p=[(cx+math.cos(a0+k*.32)*r,cy+math.sin(a0+k*.32)*r*.62) for k in range(15)]
        add(f'<path d="{smooth(p)}" fill="none" stroke="#3f9fb8" stroke-width="2.2" stroke-opacity=".55"/>')
def pad(cx,cy,r,cut):
    p=[(cx,cy)]+[(cx+math.cos(cut+.22+k*(6.283-.44)/18)*r*(1+.02*math.sin(k*2.1)),cy+math.sin(cut+.22+k*(6.283-.44)/18)*r*.86) for k in range(19)]
    d=f"M{cx} {cy}L"+smooth(p[1:])[1:]+"Z"
    add(f'<path d="{d}" transform="translate(9 14)" fill="#0b3a44" opacity=".18"/>')
    add(f'<path d="{d}" fill="url(#pad)" stroke="#124a3c" stroke-width="2.4"/>')
    for k in range(9):
        a=cut+.55+k*.65;add(f'<path d="{smooth([(cx,cy),(cx+math.cos(a+.05)*r*.5,cy+math.sin(a+.05)*r*.43),(cx+math.cos(a)*r*.88,cy+math.sin(a)*r*.75)])}" fill="none" stroke="#d6f2c4" stroke-width="1.6" stroke-opacity=".7"/>')
Fish([(150,215),(255,205),(360,250),(430,345),(470,440)],56).draw(1,[(.03,.17,-.62,.62),(.27,.47,-.98,.30),(.56,.74,-.35,.98),(.84,.97,-.9,.5)],('#5a2417',0,0))
Fish([(668,545),(590,602),(490,622),(395,590),(318,528)],43).draw(2,[(.05,.18,-.5,.55),(.36,.52,-.2,.96),(.66,.80,-.96,.2)],('#6b3410',0,0))
pad(640,120,84,2.4);pad(742,196,46,3.6);pad(98,452,62,-.6)
def lily(cx,cy,r):
    for ring,(n,L,w) in enumerate(((9,1,.30),(7,.74,.27),(5,.48,.22))):
        for k in range(n):
            a=k*6.283/n+ring*.35-1.57;P=lambda t,v:(cx+math.cos(a)*t*r*L-math.sin(a)*v*r,cy+(math.sin(a)*t*r*L+math.cos(a)*v*r)*.80)
            add(f'<path d="{smooth([P(0,0),P(.45,w*.75),P(.75,w*.52),P(1.02,0),P(.75,-w*.52),P(.45,-w*.75)],True)}" fill="url(#petal)" stroke="#b04a70" stroke-width="1.5"/>')
            add(f'<path d="{smooth([P(.3,0),P(.6,.02),P(.85,0)])}" fill="none" stroke="#c9668a" stroke-width="1" stroke-opacity=".6"/>')
    for k in range(9):
        a=k*.698;add(f'<circle cx="{cx+math.cos(a)*r*.13:.1f}" cy="{cy+math.sin(a)*r*.11:.1f}" r="{r*.05:.1f}" fill="#ffc93d" stroke="#b97a10" stroke-width=".8"/>')
lily(652,106,62)
open(sys.argv[1],'w').write('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 820 720">'+'\n'.join(out)+'</svg>')
