import { Vector3, Vector4 } from 'three';

// Lighting and the stud grid use the oriented bounds, without preview translation.
const positionedVertex = '#include <begin_vertex>\npartPosition = mat3(modelMatrix) * position;';

// Use the same square and ellipse as the generator for contact shading.
// The grid is already rotated into the placed footprint by partPosition.
export function roundCell(model, geometry) {
  const { baseSize, includeBottomPockets, pocketBaseSize } = geometry;
  const width = Math.max(baseSize, includeBottomPockets ? pocketBaseSize : 0);
  const partial = model.round?.partialPocketCount ? model.round.partialPocketSize : 0;
  return new Vector4(width / 2, model.round?.radiusLimit ?? 0, partial / 2, geometry.clearance / 2);
}

function archProfile(model) {
  const { radiusX = 0, rise = 0 } = model.arch ?? {};
  return new Vector3(radiusX, rise, Math.round(Math.abs(Math.sin(model.yaw))));
}

export const roundMask = `
  uniform vec4 roundCell;
  vec2 cellOffset(vec2 p, vec2 halfSpan, float pitch) {
    return mod(p + halfSpan + roundCell.w, pitch) - .5 * pitch;
  }
  bool hasConnector(vec2 center, vec2 halfSpan) {
    if (roundCell.y == 0.) return true;
    vec2 corner = (abs(center) + roundCell.x) / halfSpan;
    return dot(corner,corner) < roundCell.y * roundCell.y;
  }
`;

const cellMask = roundMask + `
  // The cross-section lies in XY, or ZY after a quarter turn.
  uniform vec3 arch;
  vec2 section(vec3 p) { return arch.z == 0. ? p.xy : p.zy; }
  vec3 archNormal(vec3 p) {
    vec2 n = -normalize(section(p) / (arch.xy * arch.xy));
    return arch.z == 0. ? vec3(n, 0.) : vec3(0., n.y, n.x);
  }
`;

// Approximate signed distance near the rim, exact for circular footprints.
export const ellipseDistance = `
  float ellipseDistance(vec2 p, vec2 radii) {
    vec2 uv = p / radii;
    float r = length(uv);
    return r * (r - 1.) / max(length(uv / radii), 1e-8);
  }
`;

// Frustum emits three consecutive vertices per triangle. Interpolate their
// barycentric coordinates so every edge, including a flat diagonal, is drawn
// on its own surface without a second mesh or depth bias.
export function showTriangleEdges(shader, triangleScale) {
  shader.uniforms.triangleScale = triangleScale;
  shader.vertexShader = 'varying vec3 barycentric;\n' + shader.vertexShader.replace(
    '#include <begin_vertex>', `
      #include <begin_vertex>
      barycentric = vec3(0.);
      barycentric[gl_VertexID % 3] = 1.;
    `);
  shader.fragmentShader = 'varying vec3 barycentric;\nuniform float triangleScale;\n' + shader.fragmentShader.replace(
    '#include <colorspace_fragment>', `
      #include <colorspace_fragment>
      // Glass renders its back faces into a separate refraction pass.
      #ifndef FLIP_SIDED
      if (triangleScale > 0. && gl_FrontFacing) {
        // Convert to screen pixels for consistent line weight when zooming.
        vec3 dx = dFdx(barycentric), dy = dFdy(barycentric);
        vec3 distancePx = barycentric / max(sqrt(dx*dx + dy*dy), vec3(1e-8));
        float d = min(distancePx.x, min(distancePx.y, distancePx.z)) / triangleScale;
        vec3 fill = gl_FragColor.rgb;
        float brightness = dot(fill, vec3(.21,.72,.07));
        vec3 ink = brightness < .48 ? vec3(.82,.92,1.) : vec3(.035,.075,.15);
        gl_FragColor.rgb = mix(fill, ink, .91 * (1. - smoothstep(.16,1.08,d)));
      }
      #endif
    `);
}

// Studio-only cues for flat faces. Calculate short contact shadows near the
// square studs and a reflected softbox without changing the printable shape.
export function lightReflective(material, model, geometry, rotation, triangleScale) {
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, {
      bodySize: { value: new Vector3(model.size[0],model.body,model.size[1]) },
      studPitch: { value: geometry.pitch },
      studWidth: { value: model.hasStuds ? geometry.baseSize : 0 },
      roundCell: { value: roundCell(model, geometry) },
      arch: { value: archProfile(model) },
      studRise: { value: geometry.studHeight },
      studioTurn: rotation,
      lightTransmission: { value: material.transmission },
    });
    shader.vertexShader = 'varying vec3 partPosition;\n' + shader.vertexShader.replace(
      '#include <begin_vertex>', positionedVertex);
    shader.fragmentShader = cellMask + `
      varying vec3 partPosition;
      uniform vec3 bodySize;
      uniform float studPitch, studWidth, studRise, studioTurn, lightTransmission;
      float bell(float q){ return exp(-q*q); }
    ` + shader.fragmentShader.replace('#include <normal_fragment_maps>', `
      #include <normal_fragment_maps>
      if (roundCell.y > 0.) {
        vec2 halfSpan = .5 * bodySize.xz;
        vec2 uv = partPosition.xz / halfSpan;
        vec3 n = inverseTransformDirection(normal,viewMatrix);
        // Smooth only the outer wall, keeping square connector walls flat.
        vec2 d = abs(cellOffset(partPosition.xz, halfSpan, studPitch));
        float eps = .00001 * studPitch;
        bool cut = roundCell.z > 0. && partPosition.y <= studRise + eps && max(d.x,d.y) < roundCell.z + eps;
        if (!cut && abs(n.y) < .01 && length(uv) >= roundCell.y) {
          vec2 side = normalize(uv / bodySize.xz);
          normal = normalize(mat3(viewMatrix) * vec3(side.x,0.,side.y)) * sign(dot(n.xz,side));
          nonPerturbedNormal = normal;
        }
      } else if (arch.x > 0. && abs(section(partPosition).x) < arch.x && partPosition.y <= arch.y) {
        vec3 side = archNormal(partPosition);
        float facing = dot(inverseTransformDirection(normal,viewMatrix), side);
        // The two flat end faces are perpendicular to the tunnel wall.
        if (abs(facing) > .01) {
          normal = normalize(mat3(viewMatrix) * side) * sign(facing);
          nonPerturbedNormal = normal;
        }
      }
    `).replace('#include <opaque_fragment>', `
      {
      vec3 p = partPosition;
      vec3 n = inverseTransformDirection(normal,viewMatrix);
      vec3 ray = inverseTransformDirection(reflect(-normalize(vViewPosition),normal),viewMatrix);
      vec2 halfSpan = bodySize.xz*.5;
      float width = max(bodySize.x,bodySize.z);
      float y = p.y-bodySize.y;
      float elevation = clamp(p.y/bodySize.y,0.,1.);
      float rise = studWidth > 0. ? clamp(y/studRise,0.,1.) : 0.;
      vec2 cell = cellOffset(p.xz,halfSpan,studPitch);
      float contact = length(max(abs(cell)-vec2(studWidth*.5),0.));
      float ao = 1.;
      if(studWidth>0. && abs(y)<.00015*studPitch && abs(n.y)>.99){
        if(hasConnector(p.xz-cell,halfSpan)){
          ao = 1.-.55*bell(contact/(.07*studPitch))-.15*bell(contact/(.15*studPitch));
        }
      }else if(studWidth>0. && y>0.){
        ao = .51+.49*sqrt(rise);
      }else if(abs(n.y)<.01){
        ao = .51+.49*smoothstep(-.02,.34,elevation);
      }else if(y<0. && p.y>0. && n.y<0.){
        ao = .69;
      }
      vec3 cardRay = normalize(ray + .66 * (p-vec3(0.,bodySize.y*.5,0.))/width);
      float axis = cos(studioTurn)*cardRay.z+sin(studioTurn)*cardRay.x;
      float spread = .064+.24*roughnessFactor;
      float card = bell((axis+.64)/spread)+.42*bell((axis-.27)/(spread*1.6));
      float v = dot(normal,normalize(vViewPosition));
      float fresnel = pow(1.-clamp(v,0.,1.),3.);
      float gloss = 1.-roughnessFactor;
      // Warm reflected floor and broad highlight bands in polished surfaces.
      float metal = metalnessFactor * (1.-.6*roughnessFactor);
      vec3 reflection = mix(vec3(1.),vec3(1.,.79,.65),.9);
      float band = .38+1.6*card + .36*rise;
      outgoingLight *= mix(vec3(1.),reflection*band,metal);
      outgoingLight += vec3(.24,.23,.22)*card*card*gloss*metal;
      outgoingLight *= ao;
      outgoingLight += (.13*card+.055*fresnel)*gloss*gloss*(1.-metal);
      if(lightTransmission>0.){
        float glint = (.022+.13*fresnel+.13*card*card)*gloss;
        outgoingLight = mix(outgoingLight,outgoingLight*.63+vec3(.69,.86,1.)*glint,lightTransmission);
      }
      }
      #include <opaque_fragment>
    `);
    showTriangleEdges(shader, triangleScale);
  };
}

// For plastic, bend the lighting normal in a narrow strip at
// each molded edge. Keep the exact, flat-sided mesh for fitting and export.
export function lightPlastic(material, model, geometry, rotation, triangleScale) {
  const { pitch, studHeight, baseSize, angleDegrees, pocketBaseSize, includeBottomPockets } = geometry;
  const angle = angleDegrees * Math.PI / 180;
  // Signed plane distance in the same oriented coordinates as partPosition.
  // Each plane spans the full face, independent of how the grid divides it.
  const roof = new Vector4(0, 0, 0, 0);
  const crossRoof = new Vector4(0, 0, 0, 0);
  if (model.slope) {
    const { grade, ridgeZ, gradeX, ridgeX, inverted } = model.slope;
    const vertical = inverted ? -1 : 1;
    const level = inverted ? 0 : model.body;
    roof.set(-Math.sin(model.yaw) * grade, vertical, -Math.cos(model.yaw) * grade, ridgeZ * grade - level)
      .divideScalar(Math.hypot(1, grade));
    if (model.slope.ridgeTile) {
      // The second face mirrors the first about the centre of the tile.
      crossRoof.set(-roof.x, roof.y, -roof.z, roof.w);
    } else if (gradeX !== undefined) {
      crossRoof.set(-Math.cos(model.yaw) * gradeX, vertical, Math.sin(model.yaw) * gradeX, ridgeX * gradeX - level)
        .divideScalar(Math.hypot(1, gradeX));
    }
  }
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, {
      bodySize: { value: new Vector3(model.size[0],model.body,model.size[1]) },
      studPitch: { value: pitch },
      roofPlane: { value: roof },
      crossPlane: { value: crossRoof },
      convexCorner: { value: !!(model.slope?.convex || model.slope?.ridgeTile) },
      studioTurn: rotation,
      studRise: { value: studHeight },
      studHalf: { value: model.hasStuds ? baseSize / 2 : 0 },
      socketHalf: { value: includeBottomPockets && model.arch?.pocketCount !== 0 ? pocketBaseSize / 2 : 0 },
      roundCell: { value: roundCell(model, geometry) },
      arch: { value: archProfile(model) },
      slope: { value: new Vector3(Math.cos(angle),Math.sin(angle),Math.tan(angle)) }
    });
    shader.vertexShader = 'centroid varying vec3 partPosition;\n' + shader.vertexShader.replace(
      '#include <begin_vertex>', positionedVertex);
    shader.fragmentShader = cellMask + ellipseDistance + `
      centroid varying vec3 partPosition;
      uniform vec3 bodySize, slope;
      uniform vec4 roofPlane, crossPlane;
      uniform bool convexCorner;
      uniform float studioTurn, studPitch, studRise, studHalf, socketHalf;
      vec3 roundedNormal(vec3 p, vec3 fallback, out float occlusion) {
        float body = bodySize.y;
        vec2 halfSpan = bodySize.xz * .5;
        vec2 cell = cellOffset(p.xz,halfSpan,studPitch);
        bool activeCell = hasConnector(p.xz-cell, halfSpan);
        vec2 d = abs(cell);
        // Combine the nearest face normals within about 0.2 mm on the standard grid.
        float radius = .021 * studPitch;
        float eps = .00001 * studPitch;
        // An inverted inner corner lifts only where both planes rise above the base.
        float along = dot(roofPlane.xz, p.xz) + roofPlane.w;
        float across = dot(crossPlane.xz, p.xz) + crossPlane.w;
        bool overhang = roofPlane.y < 0. &&
          (convexCorner || crossPlane.y == 0. ? max(along, across) : min(along, across)) > 0.;
        if (abs(section(p).x) < arch.x) overhang = true;
        bool stud = studHalf > 0. && p.y > body + eps;
        float opening = activeCell ? socketHalf : roundCell.z;
        bool pocket = !overhang && opening > 0. && p.y > eps && p.y <= studRise + eps && max(d.x,d.y) < opening + eps;
        if (stud || pocket) {
          float h = stud ? p.y - body : p.y;
          // Partial pockets open onto the curved rim and have straight walls.
          vec3 taper = activeCell ? slope : vec3(1.,0.,0.);
          float span = (stud ? studHalf : opening) - h * taper.z;
          radius = max(eps, min(radius, min(.16 * studRise, .38 * span)));
          vec2 sides = clamp(1. - (span - d) * taper.x / radius, 0., 1.);
          float cap = max(0., 1. - (studRise - h) / radius);
          float root = .65 * max(0., 1. - h / (.58 * radius));
          vec3 n = vec3(sign(cell.x) * sides.x * taper.x, (sides.x + sides.y) * taper.y + cap + root, sign(cell.y) * sides.y * taper.x);
          occlusion = stud ? 1. - .54 * exp(-h / (.055 * studPitch)) : .75 - .35 * h / studRise;
          return dot(n,n) > 0. ? normalize(n) * (stud ? 1. : -1.) : fallback;
        }
        vec3 q = p - vec3(0., body * .5, 0.);
        vec3 face = max(1. - (.5 * bodySize - abs(q)) / radius, 0.) * sign(q);
        if (roundCell.y > 0.) {
          vec2 gradient = p.xz / (halfSpan * halfSpan);
          float blend = abs(fallback.y) < .01 ? 1. : saturate(1. + ellipseDistance(p.xz, halfSpan) / radius);
          face.xz = gradient * (blend / max(length(gradient), 1e-8));
        } else if (arch.x > 0.) {
          float blend = saturate(1. - ellipseDistance(section(p), arch.xy) / radius);
          face += blend * archNormal(p);
        }
        occlusion = 1. - .68 * exp(-p.y / (.39 * studPitch));
        if (roofPlane.y != 0.) {
          float distanceToRoof = -dot(roofPlane, vec4(p, 1.));
          vec3 roofNormal = roofPlane.xyz;
          float crease = 0.;
          if (crossPlane.y != 0.) {
            float crossDistance = -dot(crossPlane, vec4(p, 1.));
            float delta = crossDistance - distanceToRoof;
            // The nearer plane forms a convex ridge, the farther one a valley.
            float weight = smoothstep(-radius, radius, convexCorner ? -delta : delta);
            roofNormal = normalize(mix(roofNormal, crossPlane.xyz, weight));
            distanceToRoof = convexCorner ? min(distanceToRoof, crossDistance) : max(distanceToRoof, crossDistance);
            if (!convexCorner) crease = .24 * exp(-abs(delta) / (radius * 1.5));
          }
          float blend = saturate(1. - distanceToRoof / radius);
          face += blend * roofNormal;
          occlusion = mix(occlusion, 1. - crease, blend);
        }
        if (p.y > body - eps || p.y < eps) {
          // Blend the deck into the foot of a stud or the lip of a socket.
          bool deck = p.y > body - eps;
          float width = deck ? (activeCell ? studHalf : 0.) : opening;
          float gap = length(max(d - width, 0.));
          occlusion = deck && width > 0. ? 1. - .6 * exp(-gap / (.048 * studPitch)) : 1.;
          if (width > 0. && gap < .58 * radius) {
            vec2 wall = sign(cell) * max(1. - abs(d - width) / (.58 * radius), 0.);
            face.xz += wall * (deck ? 1. : -1.) * slope.x / (1.54 + slope.y);
          }
        }
        return dot(face,face) > 0. ? normalize(face) : fallback;
      }
    ` + shader.fragmentShader.replace('#include <normal_fragment_maps>', `
      #include <normal_fragment_maps>
      float occlusion;
      vec3 surface = roundedNormal(partPosition, inverseTransformDirection(normal,viewMatrix), occlusion);
      normal = normalize(mat3(viewMatrix) * surface);
      // Filter the small specular highlights along the rim.
      nonPerturbedNormal = mix(nonPerturbedNormal,normal,0.43);
      // A faint surface grain anchored in the part, independent of the camera.
      vec3 q = fract(partPosition * vec3(13.13,15.77,14.31));
      q += dot(q, q.yzx + 33.33);
      float grain = fract((q.x + q.y) * q.z) - .5;
      roughnessFactor = clamp(roughnessFactor + .038 * grain * roughnessFactor, 0., 1.);
      diffuseColor.rgb *= 1. + .035 * grain;
    `).replace('#include <aomap_fragment>', `
      #include <aomap_fragment>
      // The ground fades out when looking up into the pockets.
      reflectedLight.indirectDiffuse *= occlusion * (.75 + .46 * max(0., -surface.y));
      reflectedLight.indirectSpecular *= occlusion * .66;
      vec3 offset = (partPosition - vec3(0.,bodySize.y * .5,0.)) / max(max(bodySize.x,bodySize.z),bodySize.y);
      float c = cos(studioTurn), s = sin(studioTurn);
      vec3 toKey = vec3(-.6 * c - .8 * s, .36, .6 * s - .8 * c);
      float lightFalloff = 1. + dot(offset, toKey);
      reflectedLight.directDiffuse *= mix(.44,1.,occlusion) * lightFalloff;

      // Local softboxes rotate with the environment. The position offset
      // gives their reflections parallax across a flat side wall.
      vec3 ray = inverseTransformDirection(reflect(-normalize(vViewPosition),normal),viewMatrix);
      vec3 r = normalize(ray + offset * .85);
      float side = r.x * c - r.z * s;
      float depth = r.z * c + r.x * s;
      float spread = .10 + .6 * pow2(material.roughness);
      float panel = smoothstep(0.,.6,-side) * exp(-pow2((r.y-.58)/(spread * 1.65)));
      panel += .74 * smoothstep(.1,.45,-depth) * exp(-pow2((side-.32)/spread)) * smoothstep(-.4,.15,r.y);
      panel += .32 * smoothstep(.2,.6,-side) * exp(-pow2((r.y+.34)/spread)) * smoothstep(.1,.7,-depth);
      panel += .4 * smoothstep(.35,.8,depth) * exp(-pow2((side+.44)/spread));
      panel += .11 * smoothstep(.3,.85,side) * exp(-pow2((r.y+.28)/(spread*1.6)));
      float v = saturate(dot(normal,normalize(vViewPosition)));
      vec3 fresnel = F_Schlick(material.specularColor, material.specularF90, v);
      reflectedLight.indirectSpecular += panel * (1.-material.roughness) * 5.2 * fresnel * occlusion;
      reflectedLight.indirectSpecular *= .28 + .72 * smoothstep(-.4,.05,surface.y);
      reflectedLight.directSpecular *= .08 * occlusion;
    `);
    showTriangleEdges(shader, triangleScale);
  };
}
