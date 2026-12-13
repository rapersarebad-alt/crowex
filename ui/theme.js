// Applies Crowex settings to CSS variables. Shared by chrome.html and the crowex:// pages.
window.CX_PRESETS={
  paper:{bg:'#f6f4ef',ink:'#2b2e35',accent:'#8fb3ea'},
  mist:{bg:'#eef2f5',ink:'#27303b',accent:'#9fd3cc'},
  sage:{bg:'#f0f4ee',ink:'#2c352c',accent:'#acd3a5'},
  blush:{bg:'#f9f2f2',ink:'#3a2e31',accent:'#efb0bf'},
  lavender:{bg:'#f3f1f8',ink:'#2f2b3a',accent:'#c3b3f0'},
  slate:{bg:'#1f2228',ink:'#e6e8ec',accent:'#a3c3f0'},
  night:{bg:'#181a22',ink:'#e4e6ef',accent:'#c0b3f2'},
  nocta:{bg:'#0a0a0b',ink:'#e9e6df',accent:'#e9e6df'}
};
window.CX_FONTS={inter:['CxInter','CxTight'],tight:['CxTight','CxTight'],system:['system-ui','system-ui'],serif:['CxInter','CxSerif'],mono:['CxMono','CxMono']};
function cxLum(hex){const n=parseInt(hex.slice(1),16),c=[n>>16,n>>8&255,n&255].map(v=>{v/=255;return v<=.03928?v/12.92:((v+.055)/1.055)**2.4});return .2126*c[0]+.7152*c[1]+.0722*c[2]}
window.cxApply=function(s){
  const a=s.appearance,r=document.documentElement.style,f=CX_FONTS[a.font]||CX_FONTS.inter;
  r.setProperty('--u-bg',a.bg);r.setProperty('--u-ink',a.ink);r.setProperty('--u-accent',a.accent);r.setProperty('--u-acc-ink',cxLum(a.accent)>.38?'#1d2128':'#fff');
  r.setProperty('--u-shine',a.shine);r.setProperty('--u-glow',a.glow);r.setProperty('--u-r',a.radius+'px');
  r.setProperty('--u-scale',a.scale);r.setProperty('--u-motion',a.reduce_motion?0:a.motion);
  r.setProperty('--u-font',f[0]);r.setProperty('--u-disp',f[1]);
  const light=cxLum(a.bg)>.4;document.documentElement.classList.toggle('light',light);document.documentElement.classList.toggle('dark',!light);
  document.documentElement.classList.toggle('still',!!a.reduce_motion);
  return light;
};
