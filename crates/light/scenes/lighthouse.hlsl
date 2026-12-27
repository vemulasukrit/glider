#define CAM float3(0.0,22.0,0.0)
#define LOOK float3(-9.0,20.8,120.0)
#define LENS 70.0
#define FSTOP 5.6
#define SUN float2(-55.0,-7.0)
#define CLOUDS 1.0
#define HAZE 0.000015
#define TOP 60.0
#define FAR 9000.0
#define EV 0.1
#define OWN_SKY

#define LH float3(2.0,14.0,125.0)

float3 own_sky(float3 d, float3 air){
    float az = atan2(d.x, d.z);
    float y = max(d.y, 0.0);
    float2 w = float2(az*3.0, y*16.0);
    w += float2(fbm(w*0.9,3), fbm(w*0.9+7.0,3))*1.4;
    float a = fbm(w*float2(0.8,1.1),5);
    float b = fbm(w*float2(2.3,2.0)+13.0,4);
    float3 col = lerp(float3(0.13,0.15,0.185), float3(0.42,0.44,0.47), smoothstep(0.32,0.7,a));
    col *= 0.8 + 0.4*b;
    float2 lw = float2(az*9.0, y*48.0);
    lw += (float2(fbm(lw*0.8+3.0,3), fbm(lw*0.8+21.0,3))-0.5)*2.2;
    float scud = smoothstep(0.47,0.66,fbm(lw*float2(0.7,0.9),5))*smoothstep(0.022,0.05,y);
    col = lerp(col, float3(0.085,0.1,0.135)*(0.7+0.8*b), scud*0.85);
    col = lerp(col, float3(0.14,0.16,0.2), smoothstep(0.07,0.14,y + (a-0.5)*0.08)*0.6);
    col = lerp(col, float3(0.4,0.43,0.47), smoothstep(0.25,0.8,y));
    float gap = exp(-pow((az+0.19)/0.2,2.0)) + 0.35*exp(-pow((az-0.25)/0.3,2.0));
    float band = smoothstep(0.004,0.018,y)*smoothstep(0.065,0.025,y + (b-0.5)*0.07);
    col = lerp(col, float3(1.15,1.08,0.92), saturate(gap*band*(0.45+1.1*smoothstep(0.35,0.65,b))));
    col = lerp(col, float3(0.3,0.33,0.37), smoothstep(0.022,0.0,y)*0.6);
    float sx = az + y*0.8;
    float squall = smoothstep(0.5,0.68,fbm(float2(sx*11.0, 2.0),3))*smoothstep(0.095,0.04,y);
    float streak = 0.75 + 0.5*noise(float2(sx*220.0, y*9.0));
    col = lerp(col, float3(0.17,0.2,0.235)*streak, squall*0.75);
    float shaft = exp(-pow((az + y*0.9 + 0.075 - 0.19 + (noise(float2(y*40.0,az*25.0))-0.5)*0.025)/0.04,2.0));
    shaft += 0.7*exp(-pow((az + y*0.7 - 0.02)/0.022,2.0));
    col = lerp(col, float3(0.12,0.145,0.18)*streak, saturate(shaft*smoothstep(0.11,0.045,y))*0.85);
    return col;
}

float seaH(float2 x){
    float2 w = x + 14.0*float2(noise(x*0.025), noise(x*0.025+9.0));
    float fade = 1.0/(1.0 + max(length(x)-450.0,0.0)*0.003);
    float a = 1.0 - abs(sin(dot(w,float2(0.028,0.062))));
    float b = 1.0 - abs(sin(dot(w,float2(-0.06,0.105))+1.7));
    float h = 5.2*a*a*a*(0.5+noise(w*0.02)) + 1.6*b*b - 2.2;
    h += 1.4*(ridges(w*0.12,3)-0.5) + 0.35*(noise(w*0.8)-0.5);
    return h*fade;
}

float headH(float2 x){
    float2 q = (x - float2(12.0,129.0))/float2(30.0,21.0);
    float r = length(q) + (fbm(x*0.07,3)-0.5)*0.6;
    float top = -5.0 + 11.0*smoothstep(1.3,0.95,r) + 8.2*smoothstep(0.92,0.5,r);
    float jag = (ridges(x*0.16,4)-0.55)*12.0*smoothstep(1.35,0.95,r);
    float flatm = smoothstep(7.0,13.0,length((x - float2(6.0,125.0))*float2(0.65,1.0)));
    float h = top + jag*lerp(0.06,1.0,flatm);
    return lerp(h, floor(h/2.3)*2.3 + 2.3*smoothstep(0.55,1.0,frac(h/2.3)), 0.6*flatm);
}

float rockShape(float3 p){
    float d = (p.y - headH(p.xz))*0.45;
    if (d < 2.0) {
        float3 w = p + 1.5*noise(p*0.21);
        float away = smoothstep(0.0,4.0,13.0 - p.y);
        d += (ridges(float2(w.x*0.2 + w.z*0.11, w.y*0.055),3)-0.55)*5.0*away;
        d += (noise(float3(w.x*0.9+w.y*0.45, w.y*0.4-w.x*0.2, w.z*0.6))-0.5)*1.3;
        d += (noise(w*float3(0.55,0.22,0.55))-0.5)*1.7;
        d -= 0.55*smoothstep(0.09,0.0,abs(noise(w*float3(0.6,0.12,0.6)+4.0)-0.5))*-1.0;
        d += 0.3*smoothstep(0.08,0.0,abs(noise(w*float3(0.2,0.9,0.2))-0.5));
        if (d < 0.4) d += (fbm(p*1.7,3)-0.5)*0.45;
    }
    return d*0.6;
}

#define MIST float4(-6.0, 6.0, 112.0, 26.0)
float mist(float3 p) {
    float3 q = p; q.x += p.y * 0.8; float all = 0.0;
    [loop] for (int i = 0; i < 3; i++) {
        float3 o = i == 0 ? float3(-13.0, 1.0, 112.0) : (i == 1 ? float3(-25.0, 0.5, 122.0) : float3(4.0, 0.5, 103.0)); float2 r = i == 0 ? float2(10.0, 11.0) : float2(8.0, 6.0);
        float body = 1.0 - length((q - o) / float3(r.x, r.y, 6.0)); if (body > -0.2) all += saturate((body + (fbm(q * float3(0.45, 0.3, 0.45) + i * 7.0, 5) - 0.55) * 2.4) * 1.6);
    }
    return all * 1.1;
}
float2 map(float3 p){
    float2 all = float2((p.y - seaH(p.xz))*0.55, 1.0);
    float hb = box(p - float3(12.0,6.0,129.0), float3(46.0,14.0,34.0),0.0);
    if (hb < 1.0) add(all, rockShape(p), 2.0);
    else add(all, hb, 2.0);

    // offshore black rocks
    [loop] for (int i = 0; i < 6; i++) {
        float2 h = hash2(float2(i*3.1,7.0));
        float3 o = float3(-31.0 + i*3.9 + (h.x-0.5)*4.0, 0.8, 122.0 + h.y*30.0);
        float3 s = float3(1.6+2.6*h.y, 2.8+3.2*h.x, 2.0+2.0*h.x);
        if (i == 2) s = float3(4.5,5.5,3.5);
        float3 q = p - o;
        float bd = length(q) - 8.0;
        if (bd < 0.5) {
            q.xy = turn(q.xy, (h.x-0.5)*0.8);
            float d = ellipsoid(q, s) + (ridges(p.xz*0.5+p.y*0.3,3)-0.5)*1.5 + (noise(p*1.6)-0.5)*0.5;
            add(all, d*0.55, 2.0);
        } else add(all, bd+0.2, 2.0);
    }



    // own cliff: foreground granite and wind bent grass
    float ob = box(p - float3(-4.5,17.0,15.0), float3(5.0,4.5,5.0),0.0);
    if (ob < 0.4) {
        float g = 19.9 - 0.12*(p.x+4.0)*(p.x+4.0) - 0.05*(p.z-15.0)*(p.z-15.0) + (fbm(p.xz*0.7,3)-0.5)*1.3;
        float d = (p.y - g)*0.5;
        if (d < 0.5) d += (fbm(p*1.6,3)-0.5)*0.45;
        if (d < 0.5) {
            float3 w = p + 0.6*noise(p*0.9);
            d += 0.16*smoothstep(0.09,0.0,abs(noise(w*float3(1.3,0.5,1.3))-0.5));
            d += 0.09*smoothstep(0.1,0.0,abs(noise(w*float3(0.8,3.0,0.8)+7.0)-0.5));
        }
        if (d < 0.08) d += (noise(p*14.0)-0.5)*0.04;
        add(all, d*0.7, 8.0);
        float gy = p.y - g;
        if (gy < 0.55 && noise(p.xz*1.1) > 0.4) {
            float3 gp = float3(p.x - gy*gy*1.2, gy+0.04, p.z);
            add(all, grass(gp, 0.07, 0.32, 0.005, 3.0), 9.0);
        } else add(all, max(gy-0.45, 0.1), 9.0);
    } else add(all, ob+0.2, 8.0);

    float3 q = p - LH;
    float lb = box(q - float3(5.0,12.0,0.0), float3(14.0,16.0,8.0),0.0);
    if (lb < 0.5) {
        float ang = atan2(q.z,q.x);
        // tower
        float R = lerp(3.5,2.65,saturate(q.y/17.5));
        float tw = max(length(q.xz)-R, abs(q.y-7.75)-10.0)*0.95;
        if (tw < 0.1) {
            float row = floor(q.y/0.42);
            float mort = min(abs(frac(q.y/0.42)-0.5)*0.42, abs(frac(ang*3.0/0.75+row*0.47)-0.5)*0.75);
            tw += 0.022*smoothstep(0.17,0.21,abs(frac(q.y/0.42)-0.5)*0.42 + 0.0*mort) - (noise(p*5.0)-0.5)*0.025;
        }
        // base plinth, cornice, corbels, gallery
        add(all, tw, 3.0);
        add(all, cylinder(q - float3(0.0,0.2,0.0), 3.75, 0.9, 0.1), 10.0);
        add(all, cylinder(q - float3(0.0,17.3,0.0), 2.9, 0.18, 0.08), 10.0);
        float sa = (frac(ang*16.0/6.2832)-0.5)*6.2832/16.0*length(q.xz);
        add(all, box(float3(length(q.xz)-2.95, q.y-17.85, sa), float3(0.4,0.32,0.14),0.08)*0.8, 10.0);
        add(all, cylinder(q - float3(0.0,18.3,0.0), 3.55, 0.18, 0.05), 10.0);
        float pa = (frac(ang*28.0/6.2832)-0.5)*6.2832/28.0*3.35;
        float rr = length(q.xz)-3.35;
        float rail = max(length(float2(rr,pa))-0.04, abs(q.y-19.0)-0.6);
        rail = min(rail, length(float2(rr,q.y-19.6))-0.07);
        rail = min(rail, length(float2(rr,q.y-19.05))-0.035);
        add(all, rail*0.8, 4.0);
        // lantern
        add(all, cylinder(q - float3(0.0,18.9,0.0), 2.1, 0.5, 0.04), 3.0);
        add(all, cylinder(q - float3(0.0,20.45,0.0), 1.9, 1.05, 0.02), 5.0);
        float ba = (frac(ang*12.0/6.2832)-0.5)*6.2832/12.0*1.92;
        float bars = max(length(float2(length(q.xz)-1.93,ba))-0.055, abs(q.y-20.45)-1.05);
        bars = min(bars, length(float2(length(q.xz)-1.93, q.y-20.5))-0.045);
        add(all, bars*0.8, 4.0);
        add(all, cylinder(q - float3(0.0,21.6,0.0), 2.25, 0.14, 0.05), 4.0);
        add(all, ellipsoid(q - float3(0.0,21.65,0.0), float3(2.05,1.35,2.05)), 4.0);
        add(all, cylinder(q - float3(0.0,23.1,0.0), 0.38, 0.3, 0.06), 4.0);
        add(all, sphere(q - float3(0.0,23.55,0.0), 0.28), 4.0);
        add(all, capsule(q, float3(0.0,23.6,0.0), float3(0.0,25.2,0.0), 0.035), 4.0);
        // tower windows and door facing camera
        float3 w1 = q - float3(-0.8,6.0,-3.05);
        float3 w2 = q - float3(-0.55,12.2,-2.78);
        float wn = min(box(w1, float3(0.34,0.58,0.28),0.02), box(w2, float3(0.3,0.5,0.28),0.02));
        add(all, wn, 11.0);
        add(all, min(box(w1-float3(0.0,-0.68,-0.1), float3(0.5,0.1,0.3),0.03), box(w2-float3(0.0,-0.6,-0.1), float3(0.45,0.1,0.3),0.03)), 10.0);
        // keeper's house
        float3 h = q - float3(8.0,2.1,0.0);
        float walls = max(box(h - float3(0.0,0.9,0.0), float3(5.0,3.4,2.9),0.04), abs(h.z)*0.65 + (h.y-2.3)*0.76 - 1.9);
        add(all, walls, 3.0);
        float roof = abs(abs(h.z)*0.65 + (h.y-2.3)*0.76 - 2.02) - 0.12;
        roof = max(roof, max(abs(h.x)-5.1, abs(h.z)-3.25));
        if (roof < 0.1) roof += 0.03*frac((h.y)*3.2);
        add(all, roof*0.8, 6.0);
        add(all, box(float3(abs(h.x)-4.6, h.y-4.9, h.z), float3(0.38,0.9,0.5),0.04), 10.0);
        add(all, cylinder(float3(abs(h.x)-4.6, h.y-6.0, h.z), 0.17, 0.25, 0.03), 12.0);
        float3 hw = float3(abs(h.x-0.4)-2.4, h.y-0.7, h.z+2.9);
        add(all, box(hw, float3(0.45,0.62,0.08),0.02), 11.0);
        add(all, box(hw-float3(0.0,0.74,0.0), float3(0.62,0.12,0.13),0.02), 10.0);
        add(all, box(h - float3(0.4,-0.1,-2.9), float3(0.5,1.05,0.07),0.02), 12.0);
        // yard wall
        float3 yw = p - float3(11.0,13.9,119.0);
        float wd = box(yw, float3(6.0,0.5 + 0.5*noise(p.xz*0.8),0.28),0.1) + (noise(p*3.0)-0.5)*0.3;
        add(all, wd*0.7, 10.0);
    } else add(all, lb+0.2, 3.0);
    return all;
}

Mat mat(float id, float3 p, float3 n){
    Mat m = matte(float3(0.1,0.1,0.1), 0.8);
    float3 q = p - LH;
    if (id < 1.5) {
        m = matte(float3(0.018,0.038,0.04), 0.14);
        m.coat = 0.8;
        float2 wx = p.xz*float2(1.0,1.6);
        float lace = smoothstep(0.11,0.02,abs(fbm(wx*0.22,4)-0.5));
        float patchy = smoothstep(0.45,0.7,fbm(p.xz*0.045+3.0,4));
        float h = seaH(p.xz);
        float cap = smoothstep(0.9,2.1,h + 1.4*(fbm(wx*0.5,3)-0.5))*smoothstep(0.35,0.6,fbm(p.xz*0.06,3));
        float r = length((p.xz - float2(12.0,129.0))/float2(30.0,21.0)) + (fbm(p.xz*0.12,3)-0.5)*0.7;
        float shore = smoothstep(1.8,1.05,r);
        float streaks = fbm(float2(p.x*0.25 + p.z*0.06, p.z*1.1),4);
        float foam = saturate(cap + lace*patchy*0.6 + shore*smoothstep(0.38,0.68,streaks) + lace*shore*0.8);
        foam *= 0.35 + 1.1*fbm(p.xz*1.8,3);
        foam = saturate(foam);
        m.base = lerp(m.base, float3(0.4,0.45,0.45), foam);
        m.base = lerp(m.base, float3(0.06,0.13,0.12), smoothstep(0.3,1.5,h)*(1.0-foam)*0.5);
        float dist = length(p.xz);
        m.rough = lerp(lerp(0.14,0.7,smoothstep(130.0,500.0,dist)), 0.85, foam);
        m.coat *= (1.0 - foam)*(1.0 - smoothstep(130.0,450.0,dist));
        float mist = smoothstep(250.0,2800.0,dist)*0.75;
        m.base *= (1.0 - mist)*lerp(1.0,0.6,smoothstep(150.0,500.0,dist));
        m.glow = float3(0.13,0.16,0.195)*mist;
    } else if (id < 2.5 || (id > 7.5 && id < 8.5)) {
        float g = fbm(p*float3(0.3,0.5,0.3),4);
        float fine = fbm(p*3.0,3);
        float3 rock = lerp(float3(0.055,0.048,0.043), float3(0.19,0.15,0.125), g)*(0.6+0.8*fine);
        rock *= 1.0 - 0.6*smoothstep(0.07,0.0,abs(noise((p+noise(p*0.4))*float3(0.9,0.2,0.9))-0.5));
        float lich = smoothstep(0.58,0.68,fbm(p*1.1+5.0,4))*smoothstep(5.0,9.0,p.y);
        rock = lerp(rock, float3(0.27,0.17,0.035), lich*0.65);
        rock = lerp(rock, float3(0.24,0.25,0.21), smoothstep(0.6,0.72,fbm(p*2.3+19.0,3))*smoothstep(6.0,10.0,p.y)*0.7);
        float level = p.y + 2.5*(fbm(p.xz*0.3,3)-0.5);
        float wet = smoothstep(6.0,2.5,level);
        rock = lerp(rock, float3(0.011,0.012,0.01), smoothstep(5.0,3.0,level));
        rock = lerp(rock, float3(0.045,0.038,0.008), smoothstep(2.8,1.4,level)*smoothstep(0.4,0.6,fine));
        float turf = smoothstep(0.65,0.85,n.y)*smoothstep(9.0,12.0,p.y)*smoothstep(0.35,0.55,fbm(p.xz*0.25,3));
        float3 green = lerp(float3(0.035,0.05,0.018), float3(0.13,0.1,0.045), fbm(p.xz*1.3,3));
        m = matte(lerp(rock, green, turf), lerp(0.8,0.25,wet));
        m.coat = wet*0.6;
    } else if (id < 3.5) {
        float ang = atan2(q.z,q.x);
        float row = floor(q.y/0.42);
        float joint = max(smoothstep(0.17,0.21,abs(frac(q.y/0.42)-0.5)*0.42), smoothstep(0.47,0.495,abs(frac(ang*4.0+row*0.47)-0.5)));
        float peelN = fbm(p*float3(0.7,0.45,0.7),5) + 0.12*(noise(p*5.0)-0.5) + 0.1*smoothstep(4.0,0.0,q.y);
        peelN += 0.22*(fbm(p*3.5,3)-0.5);
        float peel = smoothstep(0.6,0.66,peelN);
        float3 paint = float3(0.66,0.65,0.6)*(0.82+0.3*fbm(p*1.7,3));
        float3 stone = float3(0.2,0.175,0.145)*(0.6+0.8*hash(float2(row, floor(ang*4.0+row*0.47))))*(0.7+0.6*fbm(p*6.0,3));
        float3 col = lerp(paint, stone, peel);
        col *= 1.0 - 0.18*joint;
        float st = noise(float2(ang*22.0, q.y*0.12));
        col = lerp(col, col*float3(0.6,0.6,0.55), smoothstep(0.45,0.75,noise(float2(ang*9.0,q.y*0.3+4.0)))*0.6);
        float len = 1.5 + 6.0*noise(float2(ang*11.0,3.0));
        float rust = smoothstep(0.55,0.75,st)*smoothstep(17.2-len,17.2,q.y)*step(q.y,17.6);
        col = lerp(col, float3(0.24,0.09,0.028), rust*0.85);
        col = lerp(col, float3(0.09,0.1,0.06), smoothstep(3.0,0.0,q.y + 2.0*(fbm(p*1.3,3)-0.5))*0.7);
        m = matte(col, 0.8);
    } else if (id < 4.5) {
        float rust = smoothstep(0.45,0.65,fbm(p*2.5,4));
        m = matte(lerp(float3(0.035,0.04,0.043), float3(0.16,0.065,0.025), rust), 0.45);
        m.coat = 0.4;
    } else if (id < 5.5) {
        float salt = fbm(p*float3(3.0,1.5,3.0),4);
        m = matte(lerp(float3(0.04,0.055,0.06), float3(0.3,0.32,0.32), smoothstep(0.45,0.8,salt)*0.7), 0.1 + 0.4*salt);
        m.coat = 1.0;
        float lamp = exp(-pow((q.y-20.35)/0.55,2.0));
        float toCam = pow(saturate(dot(normalize(q.xz), normalize(-LH.xz))),10.0);
        m.glow = float3(1.0,0.56,0.18)*(0.12 + 1.6*toCam)*lamp*(1.1-salt);
    } else if (id < 6.5) {
        float2 t = float2(p.x*3.3 + floor(p.y*3.2)*0.5, p.y*3.2);
        float3 col = float3(0.045,0.052,0.064)*(0.6+0.8*hash(floor(t)));
        col = lerp(col, float3(0.13,0.12,0.05), smoothstep(0.62,0.75,fbm(p*1.4,4)));
        m = matte(col, 0.4);
    } else if (id < 7.5) {
        m = matte(float3(0.55,0.6,0.62)*(0.8+0.3*noise(p*1.5)), 0.9);
        m.thin = 0.5;
        m.glow = float3(0.035,0.042,0.048);
    } else if (id < 9.5) {
        m = matte(lerp(float3(0.045,0.065,0.018), float3(0.24,0.18,0.075), smoothstep(0.3,0.7,noise(p.xz*5.0))), 0.6);
        m.thin = 0.45;
    } else if (id < 10.5) {
        float3 col = float3(0.2,0.18,0.155)*(0.55+0.9*fbm(p*2.5,4));
        col *= 0.7 + 0.6*hash(floor(p*float3(1.4,2.4,1.4)));
        col = lerp(col, float3(0.26,0.17,0.04), smoothstep(0.6,0.72,fbm(p*1.6,3))*0.6);
        m = matte(col, 0.75);
    } else if (id < 11.5) {
        m = matte(float3(0.015,0.02,0.025), 0.08);
        m.coat = 1.0;
        float bar = step(abs(frac(p.x*3.0)-0.5),0.07) + step(abs(frac(p.y*2.2)-0.5),0.05);
        m.base = lerp(m.base, float3(0.45,0.45,0.42), saturate(bar));
    } else {
        m = matte(float3(0.08,0.045,0.03)*(0.7+0.6*fbm(p*4.0,3)), 0.6);
    }
    return m;
}
