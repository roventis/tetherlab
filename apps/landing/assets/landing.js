(function(){
"use strict";
var root=document.documentElement,btn=document.getElementById('themeToggle'),shot=document.getElementById('heroShot');
var fine=matchMedia('(pointer:fine)').matches,reduced=matchMedia('(prefers-reduced-motion: reduce)').matches;
if(fine)document.body.classList.add('fine');
var saved=null;try{saved=localStorage.getItem('tetherlab-theme')}catch(e){}
function apply(t){root.dataset.theme=t;btn.textContent=t==='dark'?'☀ White':'☾ Dark';btn.setAttribute('aria-pressed',String(t==='dark'));
  shot.src='assets/software-login-google-'+(t==='dark'?'dark':'white')+'-v0.1.38.png';
  shot.alt='TETHERLAB software login screen in '+t+' theme';
  try{localStorage.setItem('tetherlab-theme',t)}catch(e){}}
var q=new URLSearchParams(location.search).get('theme');
if(q==='dark'||q==='light')apply(q);else if(saved==='dark'||saved==='light')apply(saved);
btn.addEventListener('click',function(){apply(root.dataset.theme==='dark'?'light':'dark')});

/* copy protection: deter casual text/image copying (buttons/links/focus unaffected) */
['contextmenu','copy','cut','dragstart','selectstart'].forEach(function(ev){
  document.addEventListener(ev,function(e){e.preventDefault()});
});
document.querySelectorAll('img').forEach(function(im){im.draggable=false});

/* live announcement banner: same-origin public endpoint, only when an
   active in-window announcement exists. Text via textContent (never
   innerHTML) so admin content cannot inject markup. Silent on error. */
(function(){
  var box=document.getElementById('announcement');
  if(!box||!window.fetch)return;
  fetch('/api/public/announcements',{headers:{'Accept':'application/json'}})
    .then(function(r){return r.ok?r.json():null})
    .then(function(data){
      var item=data&&data.items&&data.items[0];
      if(!item||typeof item.title!=='string'||typeof item.body!=='string'||!item.title||!item.body)return;
      var text=document.createElement('p');
      var title=document.createElement('strong');title.textContent=item.title;
      text.appendChild(title);
      text.appendChild(document.createTextNode(' — '+item.body));
      var close=document.createElement('button');
      close.type='button';close.className='announcement-close';
      close.setAttribute('aria-label','Dismiss announcement');
      close.textContent='\u00d7';
      close.addEventListener('click',function(){
        box.hidden=true;document.body.classList.remove('has-announcement');
      });
      box.appendChild(text);box.appendChild(close);
      box.hidden=false;document.body.classList.add('has-announcement');
    })
    .catch(function(){});
})();
var mt=document.getElementById('mtrack');if(mt)mt.innerHTML+=mt.innerHTML;

/* scroll reveal + progress (rAF-throttled) */
var els=document.querySelectorAll('.reveal');
if('IntersectionObserver' in window&&!reduced){
  var io=new IntersectionObserver(function(es){es.forEach(function(e,i){
    if(e.isIntersecting){e.target.style.transitionDelay=(Math.min(i,4)*70)+'ms';e.target.classList.add('in');io.unobserve(e.target)}})},{threshold:.1});
  els.forEach(function(el){io.observe(el)});
}else{els.forEach(function(el){el.classList.add('in')})}
setTimeout(function(){els.forEach(function(el){var r=el.getBoundingClientRect();if(r.top<innerHeight)el.classList.add('in')})},1600);
var prog=document.getElementById('progress'),ticking=false;
addEventListener('scroll',function(){if(ticking)return;ticking=true;requestAnimationFrame(function(){
  var h=document.documentElement;prog.style.width=(h.scrollTop/(h.scrollHeight-h.clientHeight)*100)+'%';ticking=false})},{passive:true});

if(!fine||reduced)return; /* touch / reduced-motion: static, no lag */

/* mouse spotlight + parallax orbs, one rAF loop, transform only */
var mx=innerWidth/2,my=innerHeight/3,tx=mx,ty=my,orbs=document.querySelectorAll('.orb'),hero=document.querySelector('.hero'),heroVisible=true;
new IntersectionObserver(function(es){heroVisible=es[0].isIntersecting}).observe(hero);
addEventListener('pointermove',function(e){tx=e.clientX;ty=e.clientY},{passive:true});
(function loop(){
  mx+=(tx-mx)*.08;my+=(ty-my)*.08;
  root.style.setProperty('--mx',mx+'px');root.style.setProperty('--my',my+'px');
  if(heroVisible){var dx=(mx/innerWidth-.5),dy=(my/innerHeight-.5);
    orbs.forEach(function(o,i){var d=(i+1)*26;o.style.transform='translate3d('+(-dx*d)+'px,'+(-dy*d)+'px,0)'})}
  requestAnimationFrame(loop);
})();

/* 3D tilt: hero stage + cards + gallery (lerped, reset on leave) */
function tilt(el,max){
  var rx=0,ry=0,trx=0,try_=0,raf=null;
  function step(){rx+=(trx-rx)*.12;ry+=(try_-ry)*.12;
    el.style.transform='rotateX('+rx.toFixed(2)+'deg) rotateY('+ry.toFixed(2)+'deg)';
    if(Math.abs(trx-rx)>.02||Math.abs(try_-ry)>.02)raf=requestAnimationFrame(step);else raf=null}
  function go(){if(!raf)raf=requestAnimationFrame(step)}
  el.addEventListener('pointermove',function(e){var r=el.getBoundingClientRect();
    var px=(e.clientX-r.left)/r.width,py=(e.clientY-r.top)/r.height;
    try_=(px-.5)*2*max;trx=(.5-py)*2*max;
    el.style.setProperty('--cx',(px*100)+'%');el.style.setProperty('--cy',(py*100)+'%');go()});
  el.addEventListener('pointerleave',function(){trx=0;try_=0;go()});
}
var stage=document.getElementById('stageTilt');if(stage)tilt(stage,7);
document.querySelectorAll('.card,.gshot').forEach(function(el){tilt(el,4.5)});

/* magnetic buttons */
document.querySelectorAll('.btn').forEach(function(b){
  b.addEventListener('pointermove',function(e){var r=b.getBoundingClientRect();
    b.style.transform='translate('+((e.clientX-r.left-r.width/2)*.18)+'px,'+((e.clientY-r.top-r.height/2)*.28)+'px)'});
  b.addEventListener('pointerleave',function(){b.style.transition='transform .45s cubic-bezier(.16,1,.3,1)';b.style.transform='';
    setTimeout(function(){b.style.transition=''},460)});
});

/* hero canvas: drifting network nodes, paused offscreen/hidden */
var cv=document.getElementById('net');
if(cv&&heroVisible!==undefined){
  var ctx=cv.getContext('2d'),W,H,nodes=[],running=true;
  function size(){W=cv.width=hero.clientWidth;H=cv.height=hero.clientHeight;
    var n=Math.min(64,Math.floor(W/22));nodes=[];
    for(var i=0;i<n;i++)nodes.push({x:Math.random()*W,y:Math.random()*H,vx:(Math.random()-.5)*.32,vy:(Math.random()-.5)*.32,r:Math.random()*1.8+1})}
  size();addEventListener('resize',size);
  new IntersectionObserver(function(es){running=es[0].isIntersecting}).observe(cv);
  document.addEventListener('visibilitychange',function(){running=!document.hidden&&heroVisible});
  (function draw(){
    requestAnimationFrame(draw);if(!running)return;
    ctx.clearRect(0,0,W,H);
    var dark=root.dataset.theme==='dark';
    for(var i=0;i<nodes.length;i++){var a=nodes[i];
      a.x+=a.vx;a.y+=a.vy;
      if(a.x<0||a.x>W)a.vx*=-1;if(a.y<0||a.y>H)a.vy*=-1;
      var md=Math.hypot(a.x-mx,a.y-(my+scrollY-hero.offsetTop));
      if(md<150){a.x+=(a.x-mx)/md*.7;a.y+=(a.y-(my+scrollY-hero.offsetTop))/md*.7}
      ctx.beginPath();ctx.arc(a.x,a.y,a.r,0,6.283);
      ctx.fillStyle=dark?'rgba(45,212,191,.75)':'rgba(13,148,136,.55)';ctx.fill();
      for(var j=i+1;j<nodes.length;j++){var b=nodes[j],d=Math.hypot(a.x-b.x,a.y-b.y);
        if(d<128){ctx.beginPath();ctx.moveTo(a.x,a.y);ctx.lineTo(b.x,b.y);
          ctx.strokeStyle=dark?'rgba(45,212,191,'+(0.16*(1-d/128))+')':'rgba(13,148,136,'+(0.2*(1-d/128))+')';
          ctx.lineWidth=1;ctx.stroke()}}}
  })();
}
})();
