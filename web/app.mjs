import {
  BRICK_ID_VERSION, IOR_VALUES, SLOPE, INNER_CORNER, TILE, CONVEX_CORNER, INVERTED_SLOPE,
  CONVEX_INVERTED_SLOPE, INVERTED_INNER_CORNER, RIDGE_TILE, ROUND_BRICK, ARCH_BRICK,
  DOOR, DOOR_DESIGNS, HANDLE_COLORS, MINIFIGURE, HAIR_STYLES, HAIR_COLORS, packRGB666,
} from '../src/brick-id.mjs';
import { MATERIAL_VALUES } from '../src/brick-mesh.mjs';
import { StudFitError, PocketFitError, hasPocketRow } from '../src/frustum-brick.mjs';
import { POSES } from '../src/minifigure.mjs';
import { defaults, standard, door, minifigure, shapeNames, profiles, properties, materialFields, presets, preset, readID, fromFile, withCode, withPhysical, studioColor, hexColor, build } from './parameters.mjs';
import { viewport } from './viewport.mjs';
import { downloadBrick } from './export.mjs';
import { mountIcons } from './icons.mjs';

const $ = id => document.getElementById(id);
const all = selector => [...document.querySelectorAll(selector)];
const listen = (id, event, fn) => $(id).addEventListener(event, fn);
const actionButton = name => document.querySelector('[data-action="' + name + '"]');
const pressed = (button, state) => button.setAttribute('aria-pressed', String(state));
const setText = (id, text) => { $(id).textContent = text; $(id).hidden = !text; };
const rounded = n => +n.toFixed(5);
let part = standard(), current, viewer, timeout;
const track = el => el.style.setProperty('--track', (el.valueAsNumber - el.min) * 100 / (el.max - el.min) + '%');
function notify(text) {
  setText('toast', text);
  clearTimeout(timeout);
  timeout = setTimeout(() => setText('toast',''), 2800);
}

mountIcons();
setText('idVersion', 'v' + BRICK_ID_VERSION);
for (const [code,value] of IOR_VALUES.entries()) {
  const hex = '0x' + code.toString(16).toUpperCase();
  const label = value.toFixed(2) + ' · ' + hex;
  const option = new Option(label, code);
  option.title = 'IOR code ' + hex;
  $('iorCode').add(option);
}
const customIOR = new Option('Custom', 'custom');
customIOR.disabled = true;
$('iorCode').add(customIOR);
// The standalone build embeds the swatches. The development server serves SVGs.
const samples = typeof STUDIO_SAMPLES === 'undefined' ? {} : STUDIO_SAMPLES;
for (const name of Object.keys(presets)) {
  const button = document.createElement('button');
  button.dataset.preset = name;
  button.title = name;
  button.setAttribute('aria-label', name);
  const key = name.toLowerCase();
  const swatch = new Image(40);
  swatch.alt = '';
  swatch.src = samples[key] ?? '/web/samples/' + key + '.svg';
  button.append(swatch, name);
  button.onclick = () => apply({ ...part, ...preset(name) });
  $('presets').append(button);
}
const metalButtons = all('[data-metalness]');
const directionButtons = all('[data-direction]');
const shapeButtons = all('[data-shape]');
// Keep the last editable brick dimensions when leaving the fixed footprint.
let brickDraft = part, figureDraft = minifigure(), doorDraft = door();
for (const [code,name] of DOOR_DESIGNS.entries()) $('doorDesign').add(new Option(name,code));
listen('doorDesign','change',()=>apply({...part,doorDesign:Number($('doorDesign').value)}));
const handleNames = [
  'Brass', 'Silver', 'Black', 'White', 'Steel', 'Graphite', 'Copper', 'Bronze',
  'Champagne', 'Rose gold', 'Pale gold', 'Ivory', 'Oak', 'Walnut', 'Mahogany', 'Burgundy',
  'Red', 'Orange', 'Yellow', 'Lime', 'Green', 'Forest', 'Teal', 'Turquoise',
  'Sky', 'Blue', 'Navy', 'Indigo', 'Purple', 'Magenta', 'Pink', 'Lavender',
];
const selectHandle = event => apply({...part,handleColor:Number(event.target.value)});
listen('handleColor','change',selectHandle);
listen('handleSwatches','change',selectHandle);
for (const [code,color] of HANDLE_COLORS.entries()) {
  const name = handleNames[code];
  $('handleColor').add(new Option(name,code));
  const swatch = document.createElement('input');
  Object.assign(swatch,{type:'radio', name:'handleSwatch', value:code, title:name+' · '+hexColor(color)});
  swatch.setAttribute('aria-label',name);
  swatch.style.backgroundColor = hexColor(color);
  $('handleSwatches').append(swatch);
}
function previewSwing(degrees) {
  const slider = $('swing');
  slider.value = degrees;
  track(slider);
  $('swingValue').value = degrees+'°';
  slider.setAttribute('aria-valuetext', degrees+'°');
  $('closeDoor').disabled = degrees === 0;
  viewer?.swing(degrees);
}
listen('swing','input',()=>previewSwing($('swing').valueAsNumber));
listen('closeDoor','click',()=>previewSwing(0));
listen('previewTile','change',()=>viewer?.threshold($('previewTile').checked));
function revealDesignControls() {
  if (matchMedia('(max-width:780px) and (min-height:501px)').matches) {
    if (current.figure) $('figurePanel').scrollIntoView({block:'start'});
    if (current.door) $('doorPanel').scrollIntoView({block:'start'});
  }
}
function chooseShape(shapeType, source) {
  const fixed = type => type === MINIFIGURE || type === DOOR;
  const switching = shapeType !== part.shapeType && (fixed(shapeType) || fixed(part.shapeType));
  const next = shapeType === MINIFIGURE ? figureDraft : shapeType === DOOR ? doorDraft : brickDraft;
  return apply({ ...(switching ? next : part), shapeType, direction: part.direction }, source);
}
for (const button of shapeButtons) {
  button.onclick = () => {
    if (chooseShape(Number(button.dataset.shape))) revealDesignControls();
  };
}
const examples = {
  brickExample: standard(),
  tileExample: { ...standard(), ...preset('Plastic'), color: studioColor('#A0A5A9'), shapeType: TILE, height: 'quad' },
  slopeExample: { ...standard(), ...preset('Plastic'), shapeType: SLOPE, studsX: 4, studsZ: 3 },
  invertedExample: { ...standard(), ...preset('Plastic'), shapeType: INVERTED_SLOPE, studsZ: 2 },
  cornerExample: { ...standard(), ...preset('Plastic'), color: studioColor('#0055BF'), shapeType: INNER_CORNER, studsZ: 2 },
  invertedInnerExample: { ...standard(), ...preset('Plastic'), color: studioColor('#008F4C'), shapeType: INVERTED_INNER_CORNER, studsZ: 2 },
  convexExample: { ...standard(), ...preset('Plastic'), color: studioColor('#60636A'), shapeType: CONVEX_CORNER, studsZ: 2 },
  convexInvertedExample: { ...standard(), ...preset('Plastic'), color: '#FFFFFF', shapeType: CONVEX_INVERTED_SLOPE, studsZ: 2 },
  ridgeTileExample: { ...standard(), ...preset('Plastic'), color: studioColor('#C45A2A'), shapeType: RIDGE_TILE, studsX: 3, studsZ: 3 },
  roundBrickExample: { ...standard(), ...preset('Plastic'), color: studioColor('#2576C2'), shapeType: ROUND_BRICK, studsX: 3, studsZ: 3 },
  archBrickExample: { ...standard(), ...preset('Plastic'), color: studioColor('#E5AD52'), shapeType: ARCH_BRICK, studsX: 4, studsZ: 1 },
  doorExample: door(),
  figureExample: minifigure('waving', { hairStyle: 'swept', hairColor: '#663D2A' }),
};
for (const [id, example] of Object.entries(examples)) listen(id,'click',()=>{
  apply(example);
  chooseView('Perspective');
  revealDesignControls();
});
const headings = ['−Z', '+X', '+Z', '−X'];
const corners = ['−X −Z', '+X −Z', '+X +Z', '−X +Z'];
const ridgeAxis = direction => direction % 2 ? 'Z' : 'X';
const tunnelAxis = direction => direction % 2 ? 'X' : 'Z';
for (const button of directionButtons) {
  button.onclick = () => apply({ ...part, direction: Number(button.dataset.direction) });
}
for (const button of metalButtons) {
  const code = Number(button.dataset.metalness);
  button.onclick = () => apply(withCode(part, 'metalness', code));
}
function level(container, field, title, min, max, change) {
  const row = document.createElement('div');
  row.className = 'level';
  const label = document.createElement('label');
  label.textContent = title;
  const input = document.createElement('input');
  Object.assign(input, { id: container==='levels' ? field+'Code' : field, type: 'range', min, max, step: 1 });
  label.htmlFor = input.id;
  const output = document.createElement('output');
  output.id = field+'Value';
  output.htmlFor.add(input.id);
  input.oninput = () => apply(change(input.valueAsNumber), input);
  row.append(label, input, output);
  $(container).append(row);
}
const sliders = Object.entries(materialFields).filter(([field]) => field !== 'iorCode' && field !== 'metalness');
for (const [field, key] of sliders) {
  level('levels',field,properties[key][0],0,MATERIAL_VALUES[key].length-1,value=>withCode(part,field,value));
}
const joints = {
  head:['Head',-90,90], leftArm:['Left arm',-90,180], rightArm:['Right arm',-90,180],
  leftLeg:['Left leg',-60,90], rightLeg:['Right leg',-60,90],
};
const withFigure = fields => ({ ...part, figure: { ...part.figure, ...fields } });
for (const [key, [title,min,max]] of Object.entries(joints)) {
  level('joints', key, title, min, max, value=>withFigure({pose:{...part.figure.pose,[key]:value}}));
}
const poseButtons = all('[data-pose]');
for (const button of poseButtons) {
  button.onclick = () => apply(withFigure({pose:POSES[button.dataset.pose]}));
}
for (const style of HAIR_STYLES) $('hairStyle').add(new Option(style[0].toUpperCase()+style.slice(1),style));
for (const color of HAIR_COLORS) $('hairPalette').append(new Option('',hexColor(color)));
listen('hairStyle','change',()=>apply(withFigure({hairStyle:$('hairStyle').value})));
listen('hairColor','input',()=>apply(withFigure({hairColor:$('hairColor').value})));
const figureColors = all('#figureColors input');
for (const input of figureColors) {
  input.oninput = () => apply(input.id==='torsoColor'
    ? { ...part, color:studioColor(input.value) } : withFigure({[input.id]:input.value}));
}
listen('matchArms','change',()=>apply(withFigure({armColor:$('matchArms').checked ? 'torso' : part.color})));

function showFigure(figure) {
  let poseName='Custom';
  for (const button of poseButtons) {
    const pose=POSES[button.dataset.pose];
    const active=Object.keys(joints).every(k=>pose[k]===figure.pose[k]);
    pressed(button,active);
    if (active) poseName=button.textContent;
  }
  $('poseName').textContent=poseName;
  $('hairStyle').value=figure.hairStyle;
  $('hairColor').disabled=figure.hairStyle==='none';
  $('hairColor').value=figure.hairColor;
  $('hairValue').textContent=figure.hairColor;
  for (const key of Object.keys(joints)) {
    const input=$(key), value=figure.pose[key]+'°';
    input.value=figure.pose[key];
    input.setAttribute('aria-valuetext',value);
    track(input);
    $(key+'Value').value=value;
  }
  $('matchArms').checked=!figure.armColor;
  for (const input of figureColors) {
    input.value=figure[input.id] ?? part.color;
    input.title=input.value.toUpperCase();
  }
}

function property(key, title, step, unit, container, min, max) {
  const row = document.createElement('div');
  row.className='property';
  const label=document.createElement('label');
  label.htmlFor=key; label.textContent=title;
  const wrap=document.createElement('div');
  wrap.className='unit';
  const input=document.createElement('input');
  Object.assign(input,{id:key,type:'number',step:container==='geometry'?step:'any'});
  if (min !== undefined) input.min=min;
  if (max !== undefined) input.max=max;
  const suffix=document.createElement('small');
  suffix.textContent=unit||'';
  wrap.append(input,suffix);
  const slider = document.createElement('input');
  Object.assign(slider, { type: 'range', id: key+'Range', step });
  slider.setAttribute('aria-label',title+' slider');
  slider.oninput = () => {
    input.value=slider.value;
    input.dispatchEvent(new Event('input'));
  };
  row.append(label,slider,wrap);
  $(container).append(row);
}
for (const [k,[name,step,unit]] of Object.entries(profiles)) property(k,name,step,unit,'geometry');
const [iorLabel,iorMin,iorMax]=properties.ior;
property('ior',iorLabel,.01,'','iorControls',iorMin,iorMax);
for (const id of ['ior','iorRange']) $(id).setAttribute('aria-describedby','iorError iorNote');

// Keep the sliders inside the valid shape. The number fields also support
// values outside these convenient working ranges.
function geometryRanges(g, height, studless, pockets) {
  const rise = g.studHeight, angle = g.angleDegrees*Math.PI/180;
  const width = Math.min(studless ? Infinity : g.baseSize, pockets ? g.pocketBaseSize : Infinity);
  const widest = Math.max(studless ? 0 : g.baseSize, pockets ? g.pocketBaseSize : 0);
  const fraction = height==='full'?4/3:1/3;
  const inset = 2*rise*Math.tan(angle);
  const base = [inset,g.pitch-g.clearance];
  return {
    pitch:[Math.max(widest+g.clearance,pockets?rise/fraction:0),Math.max(20,g.pitch+0.001)],
    clearance:[-0.01, Math.min(Math.max(2.01,g.clearance+0.01),g.pitch-widest)],
    angleDegrees:[-1,Math.atan(width/(2*rise))*180/Math.PI],
    baseSize:base, pocketBaseSize:base,
    studHeight:[0, Math.min(width/(2*Math.tan(angle)),pockets?g.pitch*fraction:Math.max(10,rise+.05))],
  };
}
function setRange(key,value,min,max,step) {
  const range=$(key+'Range');
  range.min=rounded(Math.min(value,min));
  range.max=rounded(Math.max(value,max));
  range.step=step;
  range.value=value;
  track(range);
}

function pocketControls(studless, enabled) {
  for (const key of ['pocketBaseSize','studHeight','angleDegrees']) {
    $(key).disabled=$(key+'Range').disabled=!enabled && (studless || key==='pocketBaseSize');
  }
}

function showPockets(visible) {
  $('pockets').closest('label').hidden = !visible;
  $('pocketBaseSize').closest('.property').hidden = !visible;
}

// The last valid model stays on screen while a number is incomplete.
function apply(next, source, error = 'geoError') {
  let model;
  try {
    model = build(next,current);
  } catch(e) {
    // Resizing a corner can bring back a stud whose stored width no longer fits.
    if (e instanceof StudFitError && !current?.hasStuds && next.geometry === part.geometry) {
      $('baseSize').closest('.property').hidden=false;
      $('dimensionsPanel').open=true;
    }
    // Resizing an inverted slope or arch can restore the base and its stored pockets.
    if (e instanceof PocketFitError && !hasPocketRow(part.shapeType, part.studsZ, part.studsX) && next.geometry === part.geometry) {
      showPockets(true);
      pocketControls(false,part.geometry.includeBottomPockets);
      $('dimensionsPanel').open=true;
    }
    setText(error,e.message);
    return false;
  }
  const figure = !!model.figure;
  const isDoor = next.shapeType === DOOR;
  const changedShape = current ? part.shapeType !== next.shapeType : !!(model.slope || model.arch || figure || isDoor);
  if (current && changedShape) {
    if (current.figure) figureDraft=part;
    else if (part.shapeType === DOOR) doorDraft=part;
    else brickDraft=part;
  }
  part = figure ? { ...next, figure:model.figure } : next;
  current = model;
  viewer?.update(model, part);
  if (changedShape && (figure || isDoor)) chooseView('Perspective');
  else if (changedShape && $('camera').querySelector('span').textContent === 'Perspective') viewer?.fit('Perspective');
  const write = (id, value) => {
    const field = $(id);
    if (source !== field && field.value !== String(value)) field.value=value;
  };
  for (const id of ['geoError','colorError','idError','iorError']) setText(id,'');
  write('x',part.studsX);
  write('z',part.studsZ);
  write('shapeType',part.shapeType);
  for (const button of shapeButtons) pressed(button, part.shapeType === Number(button.dataset.shape));
  const corner = model.slope?.gradeX !== undefined;
  const ridgeTile = part.shapeType === RIDGE_TILE;
  const tile = part.shapeType === TILE || ridgeTile;
  const shapeName = shapeNames[part.shapeType];
  $('figurePanel').hidden=!figure;
  $('doorPanel').hidden=!isDoor;
  if (isDoor) {
    const design = $('doorDesign');
    if (design.length > DOOR_DESIGNS.length) design.remove(DOOR_DESIGNS.length);
    if (model.placeholder) design.add(new Option('Unassigned design '+part.doorDesign,part.doorDesign));
    design.value = part.doorDesign;
    $('handleColor').value = part.handleColor;
    $('handleSwatches').children[part.handleColor].checked = true;
    $('swing').disabled = !model.door || !viewer;
    $('previewTile').disabled = !model.door || !viewer;
    if (changedShape || model.placeholder) previewSwing(0);
  }
  $('dimensionsPanel').hidden=isDoor;
  $('footprint').hidden=$('heightControls').hidden=document.querySelector('.examples').hidden=figure || isDoor;
  $('x').disabled=$('z').disabled=figure || isDoor;
  $('colorLabel').textContent=figure?'Torso color':'Color';
  if (figure) showFigure(model.figure);
  $('shapeName').textContent=model.placeholder ? 'Unassigned' : shapeName ?? 'Rectangular';
  const noFit = model.round && !model.hasStuds;
  const partials = model.round?.partialPocketCount ?? 0;
  const hasBase = hasPocketRow(part.shapeType, part.studsZ, part.studsX);
  setText('shapeNote',model.placeholder ? 'This type has no geometry yet. Save settings as JSON or choose a listed shape to export a model.' :
    model.arch && !hasBase ? 'The feet are too narrow for pockets. Set Width (X) to at least 3 cells to add them.' :
    noFit && partials ? 'Partial pockets clear the studs below without gripping them. Try a 3 × 3 footprint for full pockets.' :
    noFit ? 'No top studs fit. Try a 3 × 3 footprint or reduce the connector widths.' : '');
  setText('placeholder',model.placeholder ? 'Type '+part.shapeType+' · Rectangular placeholder' : '');
  for (const button of all('[data-export]:not([data-export=json])')) {
    button.disabled=!viewer || model.placeholder;
  }
  for (const el of all('[data-step]')) {
    const field=el.parentElement.querySelector('input');
    el.disabled=field.disabled || (+el.dataset.step===1 ? field.valueAsNumber>=+field.max : field.valueAsNumber<=+field.min);
  }
  for (const el of all('[data-height]')) {
    el.disabled=figure || isDoor;
    pressed(el,part.height===el.dataset.height);
  }
  const heading = direction => figure || isDoor ? headings[(direction+2)%4] : (corner ? corners : headings)[direction];
  for (const button of directionButtons) {
    const direction = Number(button.dataset.direction);
    pressed(button, part.direction === direction);
    button.title = ridgeTile ? 'Ridge along '+ridgeAxis(direction) : model.arch ? 'Tunnel along '+tunnelAxis(direction) :
      'Face '+heading(direction);
  }
  for (const button of metalButtons) pressed(button, part.metalness === Number(button.dataset.metalness));
  for(const el of all('[data-preset]')) {
    const p=preset(el.dataset.preset);
    pressed(el,part.color===p.color && Object.keys(materialFields).every(k=>part[k]===p[k]) &&
      !Object.keys(part.overrides).length);
  }
  customIOR.hidden = !Object.hasOwn(part.overrides,'ior');
  setText('iorNote',customIOR.hidden ? '' : 'Save this custom index as JSON or choose an IOR preset for the brick ID.');
  write('iorCode',customIOR.hidden ? part.iorCode : 'custom');
  write('ior',rounded(model.material.ior));
  setRange('ior',model.material.ior,iorMin,iorMax,.01);
  $('ior').closest('.property').classList.toggle('changed',!customIOR.hidden);
  write('picker',part.color);
  write('hex',part.color);
  const rgb=packRGB666(part.color);
  setText('rgb666',model.id ? 'RGB666 · '+[rgb>>12, (rgb>>6)&63, rgb&63].join(' / ') : '');
  for (const [field, key] of sliders) {
    const input=$(field+'Code'), output=$(field+'Value');
    const custom=Object.hasOwn(part.overrides,key);
    const value=model.material[key];
    const display=['opacity','transmission'].includes(field)
      ? Math.round(value*100)+'%' : value.toFixed(2);
    // A custom value can lie between two stops. Only approximate the thumb position.
    let stop=part[field];
    if (custom) {
      const values=MATERIAL_VALUES[key];
      stop=values.reduce((best,n,i)=>Math.abs(n-value)<Math.abs(values[best]-value) ? i : best,0);
    }
    write(input.id,stop);
    track(input);
    output.value=display;
    output.classList.toggle('changed',custom);
    input.title=output.title=custom ? 'Custom value · slide to use an ID value' : 'Level '+part[field]+' of '+input.max;
    input.setAttribute('aria-valuetext',display+' · '+input.title);
  }
  const g=part.geometry;
  // Both widths still control the fit when the round outline excludes all cells.
  const studless = !model.hasStuds && !model.round;
  const raisedBase = !!(model.slope?.inverted || model.arch);
  const pockets = hasBase && g.includeBottomPockets;
  const ranges=geometryRanges(g,part.height,studless,pockets);
  for (const [key,[,step]] of Object.entries(profiles)) {
    write(key,g[key]);
    const [min,max]=ranges[key];
    setRange(key,g[key],(Math.floor(min/step+1e-8)+1)*step,(Math.ceil(max/step-1e-8)-1)*step,step);
  }
  const editingPocket = source === $('pocketBaseSize') || source === $('pocketBaseSizeRange');
  showPockets(hasBase || editingPocket);
  $('pockets').checked=g.includeBottomPockets;
  const singlePocket = model.slope?.convex || part.studsX === 1 || (corner && part.studsZ === 1);
  $('pocketLabel').textContent=figure ? 'Foot pockets' : raisedBase ? (singlePocket ? 'Base pocket' : 'Base pockets') : 'Bottom pockets';
  $('geometryTitle').textContent=figure ? 'Foot pocket geometry' : !hasBase ? 'Stud geometry' : tile ? 'Tile & pocket geometry' : studless ? 'Pocket geometry' : 'Stud & pocket geometry';
  $('baseSize').closest('.property').hidden=studless && source !== $('baseSize') && source !== $('baseSizeRange');
  const depthLabel=studless ? 'Pocket depth' : profiles.studHeight[0];
  document.querySelector('label[for="studHeight"]').textContent=depthLabel;
  $('studHeightRange').setAttribute('aria-label',depthLabel+' slider');
  pocketControls(studless,pockets || editingPocket);
  const tips = [model.hasStuds ? 'Stud top '+model.tip.toFixed(2)+' mm' : 'No top studs'];
  if (pockets && !noFit) tips.push('Pocket ceiling '+model.ceiling.toFixed(2)+' mm');
  else if (!partials) tips.push(raisedBase ? 'No pockets' : 'Flat bottom');
  if (partials) tips.push('Partial opening '+model.round.partialPocketSize.toFixed(2)+' mm');
  $('tips').textContent=tips.join(' · ');
  $('name').textContent=part.studsX+' × '+part.studsZ+(part.height==='quad'?' Quad':' Full')+(shapeName?' '+shapeName:'');
  let detail = tile ? 'Smooth top' : '';
  if (model.slope) {
    const { angleDegrees, angleXDegrees } = model.slope;
    const degrees = value => +value.toFixed(2)+'°';
    detail = corner && angleDegrees !== angleXDegrees ?
      'X '+degrees(angleXDegrees)+' · Z '+degrees(angleDegrees) : degrees(angleDegrees)+(corner || ridgeTile ? ' faces' : ' slope');
  }
  if (model.round) detail = part.studsX === part.studsZ ? 'Circular' : 'Elliptical';
  if (model.arch) {
    const opening = [2 * model.arch.radiusX, model.arch.rise].map(n => +n.toFixed(2));
    detail = opening.join(' × ')+' mm opening';
  }
  if (model.slope || model.round || model.arch) {
    detail += ' · '+(model.hasStuds ? model.studCount+' top stud'+(model.studCount===1?'':'s') : 'No top studs');
  }
  if (raisedBase || tile || model.round) {
    const count = model.arch?.pocketCount ?? model.round?.pocketCount ?? model.slope?.pocketCount ?? part.studsX * part.studsZ;
    if (partials) detail += ' · '+(count ? count+' full + ' : '')+partials+' partial pocket'+(partials===1?'':'s');
    else detail += ' · '+(!raisedBase && (!pockets || !count) ? 'Flat bottom' : count+' pocket'+(count===1?'':'s'));
  }
  if (figure) detail=$('poseName').textContent+' pose · '+(pockets ? '2 foot pockets' : 'Flat soles');
  if (model.door) detail=DOOR_DESIGNS[part.doorDesign]+' · Left pivot';
  setText('shapeInfo',detail);
  $('name').parentElement.classList.toggle('long-name',corner || raisedBase || ridgeTile || !!model.round || figure);
  $('degrees').textContent=part.direction*90+'°';
  const facing = ridgeTile ? ridgeAxis(part.direction)+' ridge' : model.arch ? tunnelAxis(part.direction)+' tunnel' :
    heading(part.direction);
  $('facing').textContent=' · '+facing;
  $('dimensions').textContent=model.size.map(n=>n.toFixed(2)).join(' × ')+' mm';
  $('dimensions').title=model.door ? 'Closed leaf width × depth × height.' :
    figure ? 'Posed width × depth × height.' : 'Placed X × Z × overall height. Body height '+model.body.toFixed(2)+' mm.';
  $('triangles').hidden=model.placeholder;
  actionButton('triangles').disabled=model.placeholder || !viewer;
  $('triangles').disabled=!viewer;
  $('triangleCount').textContent=model.placeholder ? '' : model.triangleCount.toLocaleString('en-US')+' triangles';
  write('id',model.id??'');
  $('id').placeholder='Paste a standard ID';
  $('copy').disabled=!model.id;
  $('custom').hidden=!!model.id;
  setText('customNote', !model.id ? 'Use JSON to keep custom values. Loading an ID restores defaults.' :
    figure ? 'ID saves hair and sitting. JSON saves all settings.' : '');
  if(viewer) setText('notice',model.material.opacity===0?'Invisible at opacity 0':'');
  return true;
}

for(const [id,key] of [['x','studsX'],['z','studsZ'],['shapeType','shapeType']]) {
  const field=$(id);
  const edit=(value,source)=>key==='shapeType' ? chooseShape(value,source) : apply({...part,[key]:value},source);
  field.addEventListener('input',()=>edit(field.valueAsNumber,field));
  field.addEventListener('blur',()=>{field.value=part[key];setText('geoError','');});
  for (const button of field.parentElement.querySelectorAll('button')) {
    button.onclick=()=>edit(part[key]+Number(button.dataset.step));
  }
}
for (const el of all('[data-height]')) el.onclick=()=>apply({...part,height:el.dataset.height});
function editGeometry() {
  const geometry=Object.fromEntries(Object.keys(profiles).map(k=>[k,$(k).valueAsNumber]));
  geometry.includeBottomPockets=$('pockets').checked;
  if(!geometry.includeBottomPockets) {
    geometry.pocketBaseSize=part.geometry.pocketBaseSize;
    if (!current.hasStuds && !current.round) {
      geometry.studHeight=part.geometry.studHeight;
      geometry.angleDegrees=part.geometry.angleDegrees;
    }
  }
  return apply({...part,geometry},document.activeElement);
}
for (const key of Object.keys(profiles)) {
  listen(key,'input',editGeometry);
  listen(key,'blur',()=>{
    if ($('pockets').checked !== part.geometry.includeBottomPockets) return;
    $(key).value=part.geometry[key];
    setText('geoError','');
  });
}
listen('pockets','change',()=>{
  // Keep the draft editable if the last pocket dimensions no longer fit.
  if (!editGeometry()) pocketControls(!current.hasStuds,true);
});
listen('geometryReset','click',()=>apply({...part,geometry:{...defaults}}));
listen('iorCode','change',()=>apply(withCode(part,'iorCode',Number($('iorCode').value))));
// During typing, an intermediate digit can itself be a valid ID value.
let beforeIndexEdit;
listen('ior','focus',()=>{beforeIndexEdit=part;});
listen('ior','input',()=>{
  const field=$('ior');
  if (!Number.isFinite(field.valueAsNumber)) return setText('iorError','Enter a number.');
  apply(withPhysical(beforeIndexEdit??part,'ior',field.valueAsNumber),field,'iorError');
});
listen('ior','blur',()=>{
  beforeIndexEdit=undefined;
  $('ior').value=rounded(current.material.ior);
  setText('iorError','');
});
listen('picker','input',()=>apply({...part,color:studioColor($('picker').value)},$('picker')));
listen('picker','change',()=>{ $('picker').value=part.color; });
listen('hex','input',()=>{
  const text=$('hex').value.trim().toUpperCase().replace(/^#/,'');
  if (!/^[0-9A-F]{6}$/.test(text)) return setText('colorError','Enter a six-digit hex color.');
  apply({...part,color:studioColor('#'+text)},$('hex'));
});
listen('hex','keydown',e=>{if(e.key==='Enter')$('hex').blur();});
listen('hex','blur',()=>{ $('hex').value=part.color;setText('colorError',''); });
function loadID() {
  try {
    const next=readID($('id').value);
    apply(next);
    return true;
  } catch(e) {
    setText('idError',e.message);
    return false;
  }
}
listen('id','focus',()=>$('id').select());
listen('id','input',()=>{
  if ($('id').value.trim().length===18) loadID();
  else setText('idError','Use 0x and 16 hexadecimal digits.');
});
listen('id','blur',()=>{
  if($('id').value!==current.id) $('id').value=current.id??'';
  setText('idError','');
});
listen('id','keydown',e=>{
  if(e.key==='Enter'&&loadID())$('id').blur();
  if(e.key==='Escape')$('id').blur();
});
listen('copy','click',async()=>{
  try { await navigator.clipboard.writeText(current.id); }
  catch {
    $('id').focus();$('id').select();
    if(!document.execCommand('copy'))return notify('Select and copy the ID from the field.');
  }
  notify('Brick ID copied');
});

function closeMenus() {
  for(const el of all('[data-toggle]')) {
    $(el.dataset.toggle).hidden=true;el.setAttribute('aria-expanded','false');
  }
}
for(const btn of all('[data-toggle]')) btn.onclick=()=>{
  const menu=$(btn.dataset.toggle), opening=menu.hidden;
  closeMenus();
  if(opening){menu.hidden=false;btn.setAttribute('aria-expanded','true');}
};
document.addEventListener('pointerdown',e=>{if(!e.target.closest('.dropdown'))closeMenus();});
document.addEventListener('focusin',e=>{if(!e.target.closest('.dropdown'))closeMenus();});

function labelView(name) {
  $('camera').querySelector('span').textContent=name;
  for (const el of all('[data-view]')) el.setAttribute('aria-current',String(el.dataset.view===name));
}
function action(name,forced) {
  const btn=actionButton(name);
  if(btn.disabled && forced===undefined)return;
  const on=forced??(btn.getAttribute('aria-pressed')!=='true');
  if(btn.hasAttribute('aria-pressed'))pressed(btn,on);
  if(name==='triangles')pressed($('triangles'),on);
  if(name==='focus'){
    document.body.classList.toggle('focus',on);
    document.querySelector('aside').inert=on;
    document.querySelector('header').inert=on;
    btn.querySelector('i').dataset.icon=on?'shrink':'expand';
    btn.title=on?'Exit expanded view (Esc)':'Expand preview';
    btn.setAttribute('aria-label',btn.title);
    mountIcons(btn);
  }
  if(name==='rotate'){
    btn.querySelector('i').dataset.icon=on?'pause':'orbit';
    btn.title=on?'Pause rotation (R)':'Auto-rotate (R)';
    mountIcons(btn);
    if(on)labelView('Perspective');
  }
  viewer?.action(name,on);
}
for (const el of all('[data-action]')) el.onclick=()=>action(el.dataset.action);
listen('triangles','click',()=>action('triangles'));
function chooseView(name) {
  closeMenus();
  action('rotate',false);
  labelView(name);
  viewer?.fit(name);
}
for(const btn of all('[data-view]')) btn.onclick=()=>chooseView(btn.dataset.view);
document.addEventListener('keydown',e=>{
  if(e.key==='Escape'){
    if(document.querySelector('.menu:not([hidden])'))closeMenus();
    else if(document.body.classList.contains('focus'))action('focus',false);
    return;
  }
  if(e.metaKey||e.ctrlKey||e.altKey||e.target.matches('input,select,textarea'))return;
  const name={f:'fit',g:'grid',r:'rotate',t:'triangles','+':'in','=':'in','-':'out'}[e.key.toLowerCase()];
  if(name){e.preventDefault();action(name);}
});
function lighting() {
  track($('ev'));track($('turn'));
  $('evText').textContent=(+$('ev').value).toFixed(2);
  $('turnText').textContent=$('turn').value+'°';
  document.querySelector('.stage').classList.toggle('light',$('backdrop').value==='Light');
  viewer?.lighting(+$('turn').value,+$('ev').value,$('backdrop').value);
}
for(const name of ['ev','turn','backdrop']) listen(name,'input',lighting);
listen('reset','click',()=>{
  closeMenus();
  apply(standard());
  brickDraft=part;
  figureDraft=minifigure();
  doorDraft=door();
  $('previewTile').checked=true;
  viewer?.threshold(true);
  $('ev').value=1;$('turn').value=0;$('backdrop').value='Slate';lighting();
  action('grid',true);action('triangles',false);chooseView('Perspective');
  $('controls').scrollTop=0;
  $('dimensionsPanel').open=false;
  notify('Reset to the gold 2 × 4');
});

function saveJSON(settings) {
  const a=document.createElement('a');
  a.href=URL.createObjectURL(new Blob([JSON.stringify(settings,null,2)],{type:'application/json'}));
  a.download='Frustum-'+part.studsX+'x'+part.studsZ+'-'+part.height+'-shape'+part.shapeType+'.json';
  a.click();
  setTimeout(()=>URL.revokeObjectURL(a.href),30000);
}
for(const el of all('[data-export]')) el.onclick=async()=>{
  closeMenus();
  const kind=el.dataset.export;
  const settings={...part,id:current.id};
  if(kind==='json')return saveJSON(settings);
  try{
    if(kind==='png')viewer.draw();
    await downloadBrick(kind,viewer.brick,settings,viewer.canvas);
  } catch(e) {notify('Export failed. '+e.message);}
};
listen('import','click',()=>{closeMenus();$('settingsFile').click();});
listen('settingsFile','change',async()=>{
  const file=$('settingsFile').files[0];
  if(!file)return;
  try{
    if(file.size>65536)throw new Error('Choose a Frustum JSON file smaller than 64 KB.');
    const next=fromFile(JSON.parse(await file.text()));
    if(apply(next)){chooseView('Perspective');notify('Settings loaded');}
  }catch(e){notify('Could not load settings. '+e.message);}
  $('settingsFile').value='';
});

try{
  viewer=viewport($('scene'),$('axes'),()=>{
    if(actionButton('rotate').getAttribute('aria-pressed')==='true')action('rotate',false);
    labelView('Perspective');
  });
}catch(e){
  console.error(e);
  setText('notice','3D preview needs WebGL 2. Enable hardware acceleration and reload.');
}
const initialID = new URLSearchParams(location.search).get('id');
if (initialID) {
  try { part = readID(initialID); }
  catch { notify('Invalid brick ID. Showing the default brick.'); }
} else if (location.hash === '#minifigure') part = examples.figureExample;
else if (location.hash === '#door') part = examples.doorExample;
window.addEventListener('hashchange',()=>{
  if (location.hash === '#minifigure') $('figureExample').click();
  if (location.hash === '#door') $('doorExample').click();
});
apply(part);
if (current?.door) revealDesignControls();
labelView('Perspective');
lighting();
