//! What the graphics card runs. Works as OpenGL 3.3 and as OpenGL ES 3.

pub const COMMON: &str = "
uniform vec3 uSky,uFloor,uUp,uDown,uKey,uKeyDir,uBack,uEye; uniform vec3 uBoxZ[3],uBoxX[3],uBoxC[3]; uniform vec2 uBoxS[3];
vec3 tone(vec3 c){ float p=max(max(c.r,c.g),max(c.b,1e-6)); if(p<.76) return c; float n=1.-.0576/(p-.52); c*=n/p; float g=1.-1./(.15*(p-n)+1.); return mix(c,vec3(n),g); }
vec3 encode(vec3 c){ c=clamp(c,0.,1.); return mix(c*12.92,1.055*pow(c,vec3(1./2.4))-.055,step(.0031308,c)); }
float dither(vec2 p){ return (fract(52.9829189*fract(dot(p,vec2(.06711056,.00583715))))-.5)/255.; }
";

pub const SHAPE_VS: &str = "
layout(location=0) in vec3 aPos; layout(location=1) in vec3 aNor; layout(location=2) in vec3 aTan; layout(location=3) in vec3 aUv;
uniform mat4 uVP; uniform sampler2D uCoarse; uniform float uTiles,uUnit,uMid; uniform vec2 uShift;
out vec3 vPos,vNor,vTan; out vec2 vUv; out float vHand;
void main(){ vUv=aUv.xy*uTiles+uShift; vHand=aUv.z<0.?-1.:1.; float h=(texture(uCoarse,vUv).r-uMid)*max(aUv.z,0.)*uUnit/uTiles;
  vPos=aPos+aNor*h; vNor=aNor; vTan=aTan; gl_Position=uVP*vec4(vPos,1.); }";

pub const SHAPE_FS: &str = "
in vec3 vPos,vNor,vTan; in vec2 vUv; in float vHand; out vec4 frag;
uniform sampler2D uColor,uNormal,uHeight,uMetal,uGlow; uniform float uLow,uHigh;
vec3 env(vec3 r,float rough){
  float b=.12+.9*rough; vec3 c=mix(uFloor,uSky,smoothstep(-b,b,r.y))*(.75+.35*abs(r.y)); float e=.02+1.5*rough*rough;
  for(int i=0;i<3;i++){ float f=dot(r,uBoxZ[i]); if(f>0.){ vec2 p=abs(vec2(dot(r,uBoxX[i]),dot(r,cross(uBoxZ[i],uBoxX[i]))))/f;
    vec2 s=1.-smoothstep(uBoxS[i]-e,uBoxS[i]+e,p), k=uBoxS[i]/(uBoxS[i]+.45*e); c+=uBoxC[i]*s.x*s.y*k.x*k.y; } }
  return c; }
void main(){
  vec4 shine=texture(uGlow,vUv); if(shine.a<.5) discard;
  vec3 N=normalize(vNor), V=normalize(uEye-vPos); float side=1.; if(dot(N,V)<-.2){ N=-N; side=-1.; }
  vec3 T=normalize(vTan-N*dot(vTan,N)), U=cross(N,T)*sign(vHand)*side;
  vec4 a=texture(uColor,vUv), b=texture(uNormal,vUv); float metal=texture(uMetal,vUv).r;
  vec3 tn=b.xyz*2.-1.; float len=length(tn); tn/=max(len,1e-3);
  vec3 n=normalize(T*tn.x+U*tn.y+N*tn.z);
  float rough=clamp(sqrt(a.a*a.a+(1.-clamp(len,0.,1.))*.35),.05,1.), ao=b.a;
  float lz=max(dot(N,uKeyDir),.12), here=texture(uHeight,vUv).r, span=max(uHigh-uLow,1e-5), block=0.;
  vec2 dir=vec2(dot(T,uKeyDir),-dot(U,uKeyDir))/lz;
  if(span>.002) for(int i=1;i<=12;i++){ float rise=span*pow(float(i)/12.,1.5); block=max(block,textureLod(uHeight,vUv+dir*rise,0.).r-here-rise); }
  float shadow=1.-.85*smoothstep(0.,.12*span+1e-6,block);
  float nv=max(dot(n,V),.05), nl=max(dot(n,uKeyDir),0.)*smoothstep(-.05,.15,dot(N,uKeyDir)); vec3 H=normalize(V+uKeyDir);
  float nh=max(dot(n,H),0.), vh=max(dot(H,V),0.), al=rough*rough, d=nh*nh*(al*al-1.)+1., k=(rough+1.)*(rough+1.)/8.;
  float spec=min(al*al/(3.14159*d*d)/(4.*(nl*(1.-k)+k)*(nv*(1.-k)+k)),30.);
  vec3 f0=mix(vec3(.04),a.rgb,metal), albedo=a.rgb*(1.-metal), F=f0+(1.-f0)*pow(1.-vh,5.);
  vec3 c=(albedo/3.14159+F*spec)*nl*shadow*uKey;
  vec4 q=rough*vec4(-1.,-.0275,-.572,.022)+vec4(1.,.0425,1.04,-.04); float g=min(q.x*q.x,exp2(-9.28*nv))*q.x+q.y; vec2 ab=vec2(-1.04,1.04)*g+q.zw;
  c+=albedo*(mix(uDown,uUp,.5+.5*n.y)+max(dot(n,uBoxZ[1]),0.)*uBoxC[1]*.12)*ao;
  c+=env(reflect(-V,n),rough)*(f0*ab.x+ab.y)*ao*mix(1.,shadow,.3);
  c+=shine.rgb*1.6;
  frag=vec4(encode(tone(c))+dither(gl_FragCoord.xy),1.); }";

pub const QUAD_VS: &str = "
out vec2 vP; void main(){ vP=vec2(gl_VertexID==1?3.:-1.,gl_VertexID==2?3.:-1.); gl_Position=vec4(vP,.9999,1.); }";

pub const BACK_FS: &str = "
in vec2 vP; out vec4 frag; uniform vec3 uRight,uTop,uAhead; uniform vec2 uLens; uniform float uGround,uShade,uLift;
void main(){ vec3 r=normalize(uAhead+uRight*vP.x*uLens.x+uTop*((vP.y-uLift)*uLens.y));
  vec3 wall=uBack*(1.12-.5*smoothstep(.1,1.,length(vP*vec2(.7,.6)))); vec3 c=wall;
  if(r.y<-.001){ vec3 p=uEye+r*(uGround-uEye.y)/r.y; float d=length(p.xz);
    vec2 off=p.xz+uKeyDir.xz/max(uKeyDir.y,.35)*.55; float s=exp(-dot(off,off)*.85)*.55+exp(-d*d*2.6)*.45;
    vec3 g=uBack*(1.28-.10*min(d,4.))*(1.-uShade*clamp(s,0.,.92)); c=mix(g,wall,smoothstep(2.2,8.,d)); }
  frag=vec4(encode(tone(c))+dither(gl_FragCoord.xy),1.); }";

pub const FLAT_FS: &str = "
in vec2 vP; out vec4 frag; uniform sampler2D uColor,uNormal,uHeight,uMetal,uGlow; uniform float uLow,uHigh,uTiles; uniform int uMode; uniform vec2 uFit,uMove;
void main(){ vec2 p=(vP-uMove)/uFit; bool off=max(abs(p.x),abs(p.y))>1.; if(off&&uMode!=8) discard; vec2 uv=vec2(p.x,-p.y)*.5+.5; uv*=uTiles;
  vec4 a=texture(uColor,uv), b=texture(uNormal,uv), g=texture(uGlow,uv); vec3 c;
  if(uMode==1) c=mix(vec3(mod(floor(gl_FragCoord.x/9.)+floor(gl_FragCoord.y/9.),2.)*.12+.6),encode(a.rgb),step(.5,g.a));
  else if(uMode==2) c=b.rgb; else if(uMode==3) c=vec3(a.a); else if(uMode==4) c=vec3(texture(uMetal,uv).r);
  else if(uMode==5) c=vec3((texture(uHeight,uv).r-uLow)/max(uHigh-uLow,1e-6)); else if(uMode==6) c=vec3(b.a);
  else if(uMode==8){ // lying flat under a lamp at the upper left
    vec3 n=normalize(b.xyz*2.-1.+vec3(0.,0.,1e-3)), l=normalize(vec3(-.55,.6,.62)), h=normalize(l+vec3(0.,0.,1.));
    float m=texture(uMetal,uv).r, r=max(a.a,.15), al=r*r, nh=max(dot(n,h),0.), d=nh*nh*(al*al-1.)+1.;
    c=a.rgb*(1.-.55*m)*(.45*b.a+max(dot(n,l),0.))+mix(vec3(.04),a.rgb,m)*min(al*al/(3.14159*d*d),6.)*.22+g.rgb*1.6;
    c=mix(vec3(mod(floor(gl_FragCoord.x/9.)+floor(gl_FragCoord.y/9.),2.)*.12+.6),encode(tone(c)),step(.5,g.a));
    if(off) c=mix(c,vec3(.72),.5); }
  else c=encode(g.rgb);
  frag=vec4(c,1.); }";
