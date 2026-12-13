// Applies Crowex settings to CSS variables. Shared by chrome.html and the crowex:// pages.
window.CX_PRESETS={
  light:{bg:'#f2f2f7',ink:'#1d1d1f',accent:'#007aff'},
  dark:{bg:'#1c1c1e',ink:'#f5f5f7',accent:'#0a84ff'},
  graphite:{bg:'#ececee',ink:'#1d1d1f',accent:'#8e8e93'},
  sand:{bg:'#f4f1ea',ink:'#2a261f',accent:'#a2845e'},
  mint:{bg:'#eef6f4',ink:'#16201e',accent:'#00a89f'},
  orchid:{bg:'#f5f1f8',ink:'#231a2a',accent:'#af52de'},
  midnight:{bg:'#111827',ink:'#eef1f7',accent:'#5e5ce6'},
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
