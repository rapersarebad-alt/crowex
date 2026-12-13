// Applies Crowex settings to CSS variables. Shared by chrome.html and the crowex:// pages.
window.CX_PRESETS={
  nocta:{bg:'#0a0a0b',ink:'#e9e6df',accent:'#e9e6df'},
  graphite:{bg:'#16171a',ink:'#e6e8ec',accent:'#9fb4d8'},
  midnight:{bg:'#0b0f1a',ink:'#dfe6f5',accent:'#7aa2ff'},
  forest:{bg:'#0c120f',ink:'#e2ebe4',accent:'#8fd3a8'},
  ember:{bg:'#120c0a',ink:'#f1e4dc',accent:'#ff9a6b'},
  sand:{bg:'#f3efe7',ink:'#26231e',accent:'#8a6a3d'},
  pearl:{bg:'#f6f7f9',ink:'#1c1e23',accent:'#3b6fe0'}
};
window.CX_FONTS={inter:['CxInter','CxTight'],tight:['CxTight','CxTight'],system:['system-ui','system-ui'],serif:['CxInter','CxSerif'],mono:['CxMono','CxMono']};
function cxLum(hex){const n=parseInt(hex.slice(1),16),c=[n>>16,n>>8&255,n&255].map(v=>{v/=255;return v<=.03928?v/12.92:((v+.055)/1.055)**2.4});return .2126*c[0]+.7152*c[1]+.0722*c[2]}
window.cxApply=function(s){
  const a=s.appearance,r=document.documentElement.style,f=CX_FONTS[a.font]||CX_FONTS.inter;
  r.setProperty('--u-bg',a.bg);r.setProperty('--u-ink',a.ink);r.setProperty('--u-accent',a.accent);
  r.setProperty('--u-shine',a.shine);r.setProperty('--u-glow',a.glow);r.setProperty('--u-r',a.radius+'px');
  r.setProperty('--u-scale',a.scale);r.setProperty('--u-motion',a.reduce_motion?0:a.motion);
  r.setProperty('--u-font',f[0]);r.setProperty('--u-disp',f[1]);
  const light=cxLum(a.bg)>.4;document.documentElement.classList.toggle('light',light);
  document.documentElement.classList.toggle('still',!!a.reduce_motion);
  return light;
};
