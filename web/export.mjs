import { Color, Mesh } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { STLExporter } from 'three/addons/exporters/STLExporter.js';
import { createFrustumBrickGeometry } from '../src/frustum-brick.mjs';
import { shapeNames } from './parameters.mjs';

// glTF applies COLOR_0 to the base colour only. Our triangles have one
// paint each, so share their attributes and emit one primitive per paint.
function groupEmissivePaint(brick) {
  const { geometry, material } = brick;
  const colors = geometry.getAttribute('color');
  const groups = new Map(), paint = new Color();
  for (let i = 0; i < colors.count; i += 3) {
    const rgb = paint.fromBufferAttribute(colors, i).getHex();
    if (!groups.has(rgb)) groups.set(rgb, []);
    groups.get(rgb).push(i, i + 1, i + 2);
  }
  geometry.setIndex([...groups.values()].flat());
  let start = 0;
  brick.material = Array.from(groups, ([rgb, indices], index) => {
    geometry.addGroup(start, indices.length, index);
    start += indices.length;
    const finish = material.clone();
    finish.emissive.multiply(paint.setHex(rgb));
    return finish;
  });
}

export async function encodeBrick(kind, mesh, settings, canvas) {
  if (kind === 'png') {
    return new Promise((resolve, reject) => {
      canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error('Could not capture the preview.')), 'image/png');
    });
  }

  if (kind === 'stl') {
    // Print the same part with fully matched edges at stud and pocket rims.
    const { studsX, studsZ, height, shapeType, geometry, figure, color, doorDesign, handleColor } = settings;
    const solid = createFrustumBrickGeometry(studsX, studsZ, {
      ...geometry, height, shapeType, doorDesign, handleColor, color, figure, allowTJunctions: false,
    });
    // STL has no node transform. Bake the turn before converting Y up to Z up.
    solid.applyQuaternion(mesh.quaternion).rotateX(Math.PI / 2);
    const data = new STLExporter().parse(new Mesh(solid, mesh.material), { binary: true });
    return new Blob([data], { type: 'model/stl' });
  }
  if (kind !== 'glb') throw new Error('Unknown export format.');

  // Keep the part's direction, omitting preview centering and the camera.
  const brick = new Mesh(mesh.geometry.clone(), mesh.material.clone());
  const shape = shapeNames[settings.shapeType];
  brick.name = `Frustum ${settings.studsX}×${settings.studsZ} ${settings.height}${shape ? ' '+shape : ''}`;
  brick.quaternion.copy(mesh.quaternion);
  brick.userData = { ...settings, brickId: settings.id };
  brick.geometry.scale(0.001, 0.001, 0.001); // Y up, metres
  const material = brick.material;
  material.wireframe = false;
  material.thickness *= 0.001;
  material.attenuationDistance *= 0.001;
  // glTF stores dim emission directly in the emissive color.
  if (material.emissiveIntensity < 1) {
    material.emissive.multiplyScalar(material.emissiveIntensity);
    material.emissiveIntensity = 1;
  }
  if (material.vertexColors && mesh.material.emissiveIntensity > 0) groupEmissivePaint(brick);
  const data = await new GLTFExporter().parseAsync(brick, { binary: true, onlyVisible: false });
  return new Blob([data], { type: 'model/gltf-binary' });
}

export async function downloadBrick(kind, mesh, settings, canvas) {
  const blob = await encodeBrick(kind, mesh, settings, canvas);
  const link = document.createElement('a');
  const shape = shapeNames[settings.shapeType];
  const suffix = shape ? '-' + shape.toLowerCase().replaceAll(' ', '-') : '';
  link.download = `Frustum-${settings.studsX}x${settings.studsZ}-${settings.height}${suffix}.${kind}`;
  link.href = URL.createObjectURL(blob);
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 30_000);
}
