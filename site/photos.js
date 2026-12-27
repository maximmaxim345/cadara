// The desk lamp ray traced in the app, and the same view at phone size. 'scale' is pixels per mm at
// the target and 'center' where it lands after cropping. Both shots use a vertical field of 35°.
const angle = { target: [-87.191, 0, 263.734], yaw: -25.955, pitch: 13.063 };

export const PHOTO = {
  size: [2400, 1900],
  lamp: [794, 566, 1634, 1370],
  look: { ...angle, distance: 2343.25, scale: 1.53397, center: [1237.33, 958.67] },
};

export const SCREEN = {
  size: [780, 1688],
  look: { ...angle, distance: 2727.95, scale: 0.98126, center: [390, 832] },
};
