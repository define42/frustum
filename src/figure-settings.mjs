// Shape 42 uses the eleven dimension bits for posture, hair color and style.
// Style 1 preserves the original 2 × 1 Full encoding for a bald figure.
export const HAIR_STYLES = Object.freeze(['short', 'none', 'swept', 'bob', 'bun']);
export const HAIR_COLORS = Object.freeze([
  0x211c1a, 0x38241e, 0x462e25, 0x663d2a, 0x805133, 0xa46e45, 0xc28b5b, 0xe9b880,
  0x582228, 0x812d22, 0xab4126, 0xd4672f, 0xe49d37, 0xf3c559, 0xf8da8e, 0xffebbd,
  0x101927, 0x384353, 0x636270, 0x908780, 0xb4bdc9, 0xdedbd5, 0xfff5e3, 0xffffff,
  0xb73660, 0xf17caa, 0x693987, 0xa486da, 0x3157ad, 0x41b5cd, 0x137368, 0x68a33a,
]);

/** Nearest palette entry by squared sRGB distance, with ties going to the lower index. */
export function hairColorIndex(color) {
  const value = rgb(color);
  let nearest = 0, distance = Infinity;
  for (const [i, shade] of HAIR_COLORS.entries()) {
    const delta = shift => ((value >> shift) & 255) - ((shade >> shift) & 255);
    const d = delta(16) ** 2 + delta(8) ** 2 + delta(0) ** 2;
    if (d < distance) { nearest = i; distance = d; }
  }
  return nearest;
}

function pose(head, leftArm, rightArm, leftLeg, rightLeg) {
  return Object.freeze({ head, leftArm, rightArm, leftLeg, rightLeg });
}

// Local +Z faces forward. Positive limb angles raise a limb toward the front.
export const POSES = Object.freeze({
  standing: pose(0, 0, 0, 0, 0),
  waving: pose(12, 8, 153, 0, 0),
  walking: pose(-8, -30, 38, 34, 0),
  sitting: pose(0, 22, 22, 90, 90),
  cheering: pose(0, 158, 158, 0, 0),
});

export const DEFAULT_FIGURE = Object.freeze({
  headColor: 0xffbd45, armColor: null, handColor: 0xffbd45, legColor: 0x234875,
  hairStyle: 'none', hairColor: HAIR_COLORS[0], pose: POSES.standing,
});

export function rgb(color) {
  if (Number.isInteger(color) && color >= 0 && color <= 0xffffff) return color;
  if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) return parseInt(color.slice(1), 16);
  throw new RangeError('Expected an sRGB color as #RRGGBB or a 24-bit integer.');
}

function checkKeys(object, spec) {
  if (!object || typeof object !== 'object' || Array.isArray(object) ||
      Object.keys(object).some(key => !Object.hasOwn(spec, key))) {
    throw new TypeError('Expected an object with only ' + Object.keys(spec).join(', ') + '.');
  }
}

/** Resolve omitted fields, named poses, explicit joint angles and sRGB colors. */
export function normalizeFigure(figure = {}, { allowReservedStyles = false } = {}) {
  checkKeys(figure, DEFAULT_FIGURE);
  const { headColor, armColor, handColor, legColor, hairStyle, hairColor, pose } = { ...DEFAULT_FIGURE, ...figure };
  const reserved = Number.isInteger(hairStyle) && hairStyle >= HAIR_STYLES.length && hairStyle < 32;
  if (!HAIR_STYLES.includes(hairStyle) && !(allowReservedStyles && reserved)) {
    throw new RangeError('Unknown minifigure hair style.');
  }
  let angles;
  if (typeof pose === 'string') {
    if (!Object.hasOwn(POSES, pose)) throw new RangeError('Unknown minifigure pose ' + pose + '.');
    angles = { ...POSES[pose] };
  } else {
    checkKeys(pose, POSES.standing);
    angles = { ...POSES.standing, ...pose };
    for (const [key, value] of Object.entries(angles)) {
      const [min, max] = key === 'head' ? [-90, 90] : key.endsWith('Arm') ? [-90, 180] : [-60, 90];
      if (!Number.isInteger(value) || value < min || value > max) {
        throw new RangeError(key + ' must be an integer from ' + min + ' to ' + max + ' degrees.');
      }
    }
  }
  return {
    headColor: rgb(headColor), armColor: armColor === 'torso' || armColor === null ? null : rgb(armColor),
    handColor: rgb(handColor), legColor: rgb(legColor), pose: angles,
    hairStyle, hairColor: HAIR_COLORS[hairColorIndex(hairColor)],
  };
}
