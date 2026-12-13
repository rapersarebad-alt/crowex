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
// original wallpapers: four soft color pools over a base, like a desktop picture
window.CX_WALLS={
  sunrise:['#9db8ff','#7cc4ff','#c79bff','#ffb07a','#ff8fb4'],
  lagoon:['#74c6e6','#5ee0d0','#5aa8ff','#9ff0c4','#4fd1ff'],
  blossom:['#ffc2d4','#ffb3c7','#d9b8ff','#ffd0a6','#ff9ec0'],
  meadow:['#a9dc8f','#b6e36b','#ffd86b','#6fd3a0','#9be7ff'],
  dusk:['#5b4fc9','#6d5df5','#ff6fa8','#ffb36b','#3d3a9e'],
  none:null
};
function cxWall(k,dark){const w=CX_WALLS[k];if(!w)return 'var(--u-bg)';
  return (dark?'linear-gradient(rgba(0,0,0,.45),rgba(0,0,0,.45)),':'')+`radial-gradient(60% 70% at 10% 10%,${w[1]} 0%,transparent 62%),radial-gradient(55% 65% at 90% 15%,${w[2]} 0%,transparent 62%),radial-gradient(70% 70% at 80% 95%,${w[3]} 0%,transparent 62%),radial-gradient(60% 60% at 15% 90%,${w[4]} 0%,transparent 62%),${w[0]}`}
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
  r.setProperty('--wallpaper',cxWall(a.wallpaper||'sunrise',!light));document.documentElement.classList.toggle('walled',a.wallpaper!=='none');
  return light;
};
