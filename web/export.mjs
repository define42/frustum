import { Mesh } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { STLExporter } from 'three/addons/exporters/STLExporter.js';

async function encode(kind, mesh, settings, canvas) {
  if (kind === 'png') {
    return new Promise((resolve, reject) => {
      canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error('Could not capture the preview.')), 'image/png');
    });
  }

  // Export only the part, independent of the camera, preview transforms and helpers.
  const brick = new Mesh(mesh.geometry.clone(), mesh.material.clone());
  if (kind === 'stl') {
    brick.geometry.rotateX(Math.PI / 2); // Z up, millimetres
    const data = new STLExporter().parse(brick, { binary: true });
    return new Blob([data], { type: 'model/stl' });
  }
  if (kind !== 'glb') throw new Error('Unknown export format.');

  brick.name = `Frustum ${settings.studsX}×${settings.studsZ} ${settings.height}`;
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
  link.download = `Frustum-${settings.studsX}x${settings.studsZ}-${settings.height}.${kind}`;
  link.href = URL.createObjectURL(blob);
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 30_000);
}
