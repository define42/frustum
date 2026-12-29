import { Vector3 } from 'three';

// Studio-only cues for flat faces. Calculate short contact shadows near the
// square studs and a reflected softbox without changing the printable shape.
export function lightSurface(material, model, geometry, rotation) {
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, {
      bodySize: { value: new Vector3(model.size[0],model.body,model.size[1]) },
      studPitch: { value: geometry.pitch },
      studWidth: { value: geometry.baseSize },
      studRise: { value: geometry.studHeight },
      studioTurn: rotation,
      lightTransmission: { value: material.transmission },
    });
    shader.vertexShader = 'varying vec3 partPosition;\n' + shader.vertexShader.replace(
      '#include <begin_vertex>', '#include <begin_vertex>\npartPosition = position;');
    shader.fragmentShader = `
      varying vec3 partPosition;
      uniform vec3 bodySize;
      uniform float studPitch, studWidth, studRise, studioTurn, lightTransmission;
      float bell(float q){ return exp(-q*q); }
    ` + shader.fragmentShader.replace('#include <opaque_fragment>', `
      {
      vec3 p = partPosition;
      vec3 n = inverseTransformDirection(normal,viewMatrix);
      vec3 ray = inverseTransformDirection(reflect(-normalize(vViewPosition),normal),viewMatrix);
      vec2 halfSpan = bodySize.xz*.5;
      float width = max(bodySize.x,bodySize.z);
      float y = p.y-bodySize.y;
      float elevation = clamp(p.y/bodySize.y,0.,1.);
      float rise = clamp(y/studRise,0.,1.);
      vec2 gridOrigin = ceil(2.*halfSpan/studPitch-.000001)*(.5*studPitch);
      vec2 d = abs(mod(p.xz+gridOrigin,studPitch)-studPitch*.5);
      float contact = length(max(d-vec2(studWidth*.5),0.));
      float ao = 1.;
      if(abs(y)<.00015*studPitch && abs(n.y)>.99){
        ao = 1.-.55*bell(contact/(.07*studPitch))-.15*bell(contact/(.15*studPitch));
      }else if(y>0.){
        ao = .51+.49*sqrt(rise);
      }else if(abs(n.y)<.01){
        ao = .51+.49*smoothstep(-.02,.34,elevation);
      }else if(y<0. && p.y>0.){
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
  };
}
