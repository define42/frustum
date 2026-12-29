import { Mesh } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { STLExporter } from 'three/addons/exporters/STLExporter.js';
import { SLOPE, INNER_CORNER } from '../src/brick-id.mjs';

const shapeNames = { [SLOPE]: 'Slope', [INNER_CORNER]: 'Inner Corner' };

async function encode(kind, mesh, settings, canvas) {
  if (kind === 'png') {
    return new Promise((resolve, reject) => {
      canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error('Could not capture the preview.')), 'image/png');
    });
  }

  // Keep the part's direction, omitting preview centering and the camera.
  const brick = new Mesh(mesh.geometry.clone(), mesh.material.clone());
  if (kind === 'stl') {
    // STL has no node transform. Bake the turn before converting Y up to Z up.
    brick.geometry.applyQuaternion(mesh.quaternion).rotateX(Math.PI / 2);
    const data = new STLExporter().parse(brick, { binary: true });
    return new Blob([data], { type: 'model/stl' });
  }
  if (kind !== 'glb') throw new Error('Unknown export format.');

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
  const data = await new GLTFExporter().parseAsync(brick, { binary: true, onlyVisible: false });
  return new Blob([data], { type: 'model/gltf-binary' });
}

export async function downloadBrick(kind, mesh, settings, canvas) {
  const blob = await encode(kind, mesh, settings, canvas);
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
