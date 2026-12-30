const paths = {
  reset: 'M3.5 4v5h5 M3.5 9A8.65 8.65 0 1 1 4.3 17',
  download: 'M12 3v12m-5-5 5 5 5-5 M3 15v4q0 2 2 2h14q2 0 2-2v-4',
  down: 'M6 9l6 6 6-6',
  right: 'M9 6l6 6-6 6',
  folder: 'M2.5 7V5q0-1.5 1.5-1.5h5l3 3h8q1.5 0 1.5 1.5v10q0 2-2 2h-15q-2 0-2-2V7Zm0 3h19',
  cube: 'M12 2 21 7v10l-9 5-9-5V7Z M3 7l9 5 9-5 M12 12v10',
  triangles: 'M12 3 22 20H2Z M7 11.5h10L12 20Z',
  layers: 'M12 2 22 7.5 12 13 2 7.5Z M2 12l10 5.5L22 12 M2 16.5 12 22l10-5.5',
  minus: 'M5 12h14',
  plus: 'M5 12h14 M12 5v14',
  fit: 'M3 8V5q0-2 2-2h3m8 0h3q2 0 2 2v3m0 8v3q0 2-2 2h-3m-8 0H5q-2 0-2-2v-3 M8 8h8v8H8Z',
  orbit: 'M15 7c4 .6 7 2.7 7 5 0 3-4.5 5.5-10 5.5S2 15 2 12c0-2.6 3.2-4.7 8-5.3 M7 4l3 2.7L7.5 10',
  grid: 'M3 3h18v18H3Z M9 3v18m6-18v18 M3 9h18M3 15h18',
  sun: 'M16.5 12a4.5 4.5 0 1 1-9 0 4.5 4.5 0 1 1 9 0Z M12 2v2m0 16v2 M2 12h2m16 0h2 M5 5l1.5 1.5m11 11L19 19 M5 19l1.5-1.5m11-11L19 5',
  expand: 'M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6',
  shrink: 'M3 9h6V3m6 0v6h6m0 6h-6v6m-6 0v-6H3',
  mouse: 'M5 9a7 7 0 0 1 14 0v6a7 7 0 0 1-14 0Z M12 6v4',
  full: 'M2 8h20v12H2Z M4 8l1-4h4l1 4m4 0 1-4h4l1 4',
  slope: 'M2 16 13 8h9v12H2Z M15 8l1-4h4l1 4',
  quad: 'M2 12h20v5H2Z M4 12l1-4h4l1 4m4 0 1-4h4l1 4',
  copy: 'M8 10q0-2 2-2h9q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2Z M4.5 16Q3 16 3 14V5q0-2 2-2h9q2 0 2 1.5',
  check: 'M4 12.5 9.5 18 20 6',
  pause: 'M8 5v14M16 5v14',
  standing: 'M14 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M7 14V9l3-1h4l3 1v5 M10 10v12m4 0V10 M10 15h4',
  waving: 'M14 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M3 3l2 5h9l3 1v5 M10 10v12m4 0V10 M10 15h4',
  walking: 'M16 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M5 13l2-4 6-1 3 4h4 M13 8l-2 6 5 3 1 5 M11 14l-3 5-5 2',
  sitting: 'M12 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M9 8v7h8v6h3 M10 8l3 4h5 M4 10v8h9 M6 18v4',
  cheering: 'M14 5a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M3 3l5 6h8l5-6 M10 9v6l-3 7m10 0-3-7V9 M10 15h4',
};

export function mountIcons(root = document) {
  for (const icon of root.querySelectorAll('i[data-icon]')) {
    const key = icon.dataset.icon;
    if (!Object.hasOwn(paths, key)) continue;
    icon.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="${paths[key]}"/>
    </svg>`;
  }
}
