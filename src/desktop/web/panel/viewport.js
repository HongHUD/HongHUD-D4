const mapView = (() => {
  // Shared read-only viewport. Coordinates stay in the source map's coordinate system.
  function vector(tag, attrs={}) {
    const el = document.createElementNS('http://www.w3.org/2000/svg',tag);
    for (const [key,value] of Object.entries(attrs)) el.setAttribute(key,String(value));
    return el;
  }
  function vtext(x,y,text,cls='') {
    const t=vector('text',{x,y,class:cls,'text-anchor':'middle','dominant-baseline':'central'});
    t.textContent=text;
    return t;
  }
  function sprite(key,size) {
    return vector('image',{x:-size/2,y:-size/2,width:size,height:size,href:catalogs.artUrl(key)});
  }
  const popover=node('aside','','node-popover');
  function hoverCard(mark,name,subtitle,body,icon) {
    function open(e) {
      if(e.buttons || e.pointerType==='touch')return;
      const rect=mark.getBoundingClientRect();
      const host=mark.closest('dialog')||document.body;
      popover.setAttribute('role','tooltip');
      popover.replaceChildren();
      if(icon)popover.append(catalogs.art(icon,'ability'));
      popover.append(node('h3',name),node('strong',subtitle));
      if(body)popover.append(node('p',body));
      host.append(popover);
      const w=popover.offsetWidth,h=popover.offsetHeight;
      const x=rect.right+14+w<innerWidth ? rect.right+14 : rect.left-14-w;
      popover.style.left=Math.max(8,Math.min(innerWidth-w-8,x))+'px';
      popover.style.top=Math.max(8,Math.min(innerHeight-h-8,rect.top-h*.3))+'px';
    }
    mark.onpointerenter=open;
    mark.onfocus=open;
    mark.onpointerleave=mark.onblur=mark.onpointerdown=()=>popover.remove();
  }

  function interactiveMark(group,label,handler) {
    group.setAttribute('aria-label',label);
    group.setAttribute('role','button');
    group.setAttribute('tabindex',0);
    group.onclick=handler;
    group.onkeydown=e=>{
      if(e.key==='Enter'||e.key===' '){e.preventDefault();handler();}
    };
  }
  function viewport(bounds,caption,tree=false) {
    const [l,t,width,height]=bounds;
    const frame=node('div','','atlas-view');
    const svg=vector('svg',{'aria-label':caption,tabindex:0});
    const plane=vector('g');
    svg.append(plane);
    const tools=node('div','','map-tools');
    frame.append(svg,tools);
    let x,y,w,h,drag;
    const meter=node('span','','scale-meter');
    const zoomOut=action('−',()=>zoom(1.25)), zoomIn=action('＋',()=>zoom(.8));
    const spanX=2200;
    const ratio=()=>svg.clientHeight/Math.max(1,svg.clientWidth)||.6;
    function constrain(pos,min,length,span){
      return span>=length ? min+length/2 : Math.max(min+span/2,Math.min(min+length-span/2,pos));
    }
    function set(cx,cy,sw,sh) {
      w=sw; h=sh;
      x=Math.max(l,Math.min(l+width,cx));
      y=Math.max(t,Math.min(t+height,cy));
      if(tree){
        x=constrain(cx,l,width,w);
        y=constrain(cy,t,height,h);
        meter.textContent=Number((spanX/w).toFixed(2))+'×';
        zoomOut.disabled=w>=spanX;
        zoomIn.disabled=w<=spanX/2;
      }
      svg.setAttribute('viewBox',[x-w/2,y-h/2,w,h].join(' '));
    }
    function reset(){
      if(tree)return set(0,t+spanX*ratio()/2,spanX,spanX*ratio());
      set(l+width/2,t+height/2,width,height);
    }
    function focus(cx,cy,span){
      if(tree)return set(cx,cy,w,w*svg.clientHeight/Math.max(1,svg.clientWidth));
      const ratio=svg.clientWidth/Math.max(1,svg.clientHeight)||1;
      set(cx,cy,span*Math.max(1,ratio),span*Math.max(1,1/ratio));
    }
    function zoom(factor,px=x,py=y){
      const rect=svg.getBoundingClientRect(),scale=svg.getScreenCTM()?.a;
      if(!scale||!rect.width)return;
      const sw=rect.width/scale,sh=rect.height/scale;
      const k=tree?Math.min(spanX,Math.max(spanX/2,sw*factor))/sw:Math.max(Math.min(width,height)/18/Math.min(sw,sh),
        Math.min(factor,Math.max(width/sw,height/sh)*1.12));
      set(px+(x-px)*k,py+(y-py)*k,sw*k,sh*k);
    }
    svg.onwheel=e=>{
      e.preventDefault();
      const p=new DOMPoint(e.clientX,e.clientY).matrixTransform(svg.getScreenCTM().inverse());
      zoom(Math.exp(Math.sign(e.deltaY)*.18),p.x,p.y);
    };
    svg.onpointerdown=e=>{
      if(e.button!==0)return;
      drag={id:e.pointerId,sx:e.clientX,sy:e.clientY,x,y,scale:svg.getScreenCTM().a};
    };
    svg.onpointermove=e=>{
      if(!drag||e.pointerId!==drag.id)return;
      const dx=e.clientX-drag.sx,dy=e.clientY-drag.sy;
      if(!svg.hasPointerCapture(e.pointerId)&&Math.hypot(dx,dy)<4)return;
      svg.setPointerCapture(e.pointerId);
      set(drag.x-dx/drag.scale,drag.y-dy/drag.scale,w,h);
    };
    svg.onpointerup=svg.onpointercancel=()=>{drag=null;};
    svg.ondblclick=reset;
    svg.onkeydown=e=>{
      const delta={ArrowUp:[0,-1],ArrowDown:[0,1],ArrowLeft:[-1,0],ArrowRight:[1,0]}[e.key];
      if(delta){e.preventDefault();set(x+delta[0]*w/8,y+delta[1]*h/8,w,h);}
    };
    tools.append(zoomOut,action(tree?'复位':'全图',reset),zoomIn);
    function resizeMap(){
      const top=y-h/2;
      set(x,top+w*ratio()/2,w,w*ratio());
    }
    if(tree){
      tools.append(meter);
      frame.classList.add('tree-map');
    }
    reset();
    return {frame,plane,focus,reset,tools,resizeMap};
  }
  function mountAtlas(map,rail,nav) {
    const layout=$('atlas');
    layout.hidden=false;
    $('slots').parentElement.hidden=true;
    layout.replaceChildren(map.frame,rail);
    if(nav)layout.append(nav);
  }
  function pointBounds(points,pad) {
    const xs=points.map(p=>p[0]),ys=points.map(p=>p[1]);
    const x=Math.min(...xs)-pad,y=Math.min(...ys)-pad;
    return [x,y,Math.max(...xs)-x+pad,Math.max(...ys)-y+pad];
  }

  return {
    hoverCard, interactiveMark, mountAtlas, pointBounds, popover, sprite, vector,
    viewport, vtext,
  };
})();
