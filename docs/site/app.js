/* NotchNeik Landing Page — Static Visual Hydration, Exact Icons & Mascots, VI/EN i18n, Release Link Sync */
(() => {
  'use strict';

  const FALLBACK_VERSION = '3.0.1';
  const REPO_API_LATEST = 'https://api.github.com/repos/toolbykien/NotchNeik/releases/latest';
  const REPO_RELEASES_LATEST = 'https://github.com/toolbykien/NotchNeik/releases/latest';

  /* 24x24 SVG paths from app/src/icons.rs */
  const CIRCLE_9 = 'M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0';
  const SPEAKER = 'M4 9.5h3l4.5-4v13L7 14.5H4z';

  const ICONS = {
    Play: [['M8 5.6v12.8a1.1 1.1 0 0 0 1.7.93l10-6.4a1.1 1.1 0 0 0 0-1.86l-10-6.4A1.1 1.1 0 0 0 8 5.6z', true]],
    Pause: [
      ['M7.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2H7.2A1.2 1.2 0 0 1 6 17.8V6.2A1.2 1.2 0 0 1 7.2 5z', true],
      ['M15.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2h-1.6a1.2 1.2 0 0 1-1.2-1.2V6.2A1.2 1.2 0 0 1 15.2 5z', true]
    ],
    Next: [
      ['M4.5 6.3v11.4a.9.9 0 0 0 1.4.74l8.3-5.7a.9.9 0 0 0 0-1.48L5.9 5.56a.9.9 0 0 0-1.4.74z', true],
      ['M17 5.5h1.6a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H17a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z', true]
    ],
    Prev: [
      ['M19.5 6.3v11.4a.9.9 0 0 1-1.4.74l-8.3-5.7a.9.9 0 0 1 0-1.48l8.3-5.7a.9.9 0 0 1 1.4.74z', true],
      ['M5.4 5.5H7a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H5.4a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z', true]
    ],
    Music: [['M9 18V5.5l11-2V16', false], ['M3 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0', false], ['M14 16a3 3 0 1 0 6 0a3 3 0 1 0-6 0', false]],
    Lyrics: [['M11 8.5a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0-9 0', false], ['M12.3 5.3l6.4 6.4', false], ['M11.2 9.7L4.7 17.7a1.15 1.15 0 0 0 1.6 1.6l8-6.5', false]],
    Timer: [['M4 13a8 8 0 1 0 16 0a8 8 0 1 0-16 0', false], ['M12 9v4l2.5 2.5', false], ['M10 2.5h4', false], ['M19 5.5l1.5 1.5', false]],
    Tray: [['M4 13l2.4-7.2a1.6 1.6 0 0 1 1.5-1.1h8.2a1.6 1.6 0 0 1 1.5 1.1L20 13', false], ['M4 13v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5', false], ['M4 13h4.5l1.5 2.5h4l1.5-2.5H20', false]],
    ListChecks: [['M11 6h9', false], ['M11 12h9', false], ['M11 18h9', false], ['M3.5 6l1.6 1.6L8 4.7', false], ['M3.5 12l1.6 1.6L8 10.7', false], ['M4 18h3', false]],
    Check: [['M5 12.5l4.5 4.5L19 7.5', false]],
    CheckCircle: [[CIRCLE_9, false], ['M8 12.3l2.8 2.8L16.3 9.5', false]],
    Circle: [[CIRCLE_9, false]],
    Clipboard: [['M9 3.5h6a1 1 0 0 1 1 1V6a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1z', false], ['M16 5h1.5A1.5 1.5 0 0 1 19 6.5v13a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-13A1.5 1.5 0 0 1 6.5 5H8', false]],
    Calendar: [['M5.5 5h13A1.5 1.5 0 0 1 20 6.5v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-12A1.5 1.5 0 0 1 5.5 5z', false], ['M4 10h16', false], ['M8.5 3v4', false], ['M15.5 3v4', false]],
    Clock: [[CIRCLE_9, false], ['M12 7.5V12l3 2', false]],
    Battery: [['M4.5 7h12A1.5 1.5 0 0 1 18 8.5v7a1.5 1.5 0 0 1-1.5 1.5h-12A1.5 1.5 0 0 1 3 15.5v-7A1.5 1.5 0 0 1 4.5 7z', false], ['M21 10.5v3', false]],
    Bolt: [['M13.4 2.5L5 13.6h6.2l-1.3 7.9L19 10.4h-6.3z', true]],
    Headphones: [['M4 18v-5a8 8 0 0 1 16 0v5', false], ['M4 15.5A1.5 1.5 0 0 1 5.5 14H7a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 19z', false], ['M20 15.5a1.5 1.5 0 0 0-1.5-1.5H17a1 1 0 0 0-1 1v4.5a1 1 0 0 0 1 1h1.5A1.5 1.5 0 0 0 20 19z', false]],
    Volume: [[SPEAKER, false], ['M15 9a4 4 0 0 1 0 6', false], ['M17.8 6.5a7.5 7.5 0 0 1 0 11', false]],
    Pin: [['M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z', false], ['M12 14v6', false]],
    PinFill: [['M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z', true], ['M12 14v6', false]],
    Folder: [['M3.5 7.5A1.5 1.5 0 0 1 5 6h4l2 2h8a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z', false]],
    File: [['M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z', false], ['M14 3v5h5', false]],
    Trash: [['M4 7h16', false], ['M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2', false], ['M6.5 7l.9 12a1.5 1.5 0 0 0 1.5 1.4h6.2a1.5 1.5 0 0 0 1.5-1.4L17.5 7', false]],
    Undo: [['M9 14L4.5 9.5 9 5', false], ['M4.5 9.5H14a5.5 5.5 0 0 1 0 11h-3', false]],
    Redo: [['M19 9.5l-4-4', false], ['M19 9.5l-4 4', false], ['M19 9.5H9.5a4.8 4.8 0 0 0 0 9.6H12', false]],
    Reset: [['M4 12a8 8 0 1 0 2.4-5.7', false], ['M4 4v4.5h4.5', false]],
    Open: [['M14 4h6v6', false], ['M20 4l-9 9', false], ['M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10', false]],
    Drop: [['M12 2.8s6.6 7 6.6 11.8a6.6 6.6 0 0 1-13.2 0C5.4 9.8 12 2.8 12 2.8z', true]],
    ChevronLeft: [['M14.5 6l-6 6 6 6', false]],
    ChevronRight: [['M9.5 6l6 6-6 6', false]],
    Expand: [['M14 4h6v6', false], ['M20 4l-6 6', false], ['M10 20H4v-6', false], ['M4 20l6-6', false]],
    Collapse: [['M14 4v6h6', false], ['M20 4l-6 6', false], ['M4 14h6v6', false], ['M4 20l6-6', false]],
    Sun: [['M8 12a4 4 0 1 0 8 0a4 4 0 1 0-8 0', false], ['M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2', false], ['M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4', false]],
    CapsLock: [['M12 4l7 7.5h-4V15H9v-3.5H5z', false], ['M9 19h6', false]],
    Mouse: [['M12 3a5.5 5.5 0 0 1 5.5 5.5v7a5.5 5.5 0 0 1-11 0v-7A5.5 5.5 0 0 1 12 3z', false], ['M6.5 10h11M12 3v7', false]],
    Gamepad: [['M7.5 7.5h9a4.5 4.5 0 0 1 4.5 4.5v2a3 3 0 0 1-5.3 1.9L14.4 14H9.6l-1.3 1.9A3 3 0 0 1 3 14v-2a4.5 4.5 0 0 1 4.5-4.5z', false], ['M8 10.5v3M6.5 12h3', false], ['M15.5 11h.01M17.5 13h.01', false]],
    Monitor: [['M3 5.5A1.5 1.5 0 0 1 4.5 4h15A1.5 1.5 0 0 1 21 5.5v10a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 15.5z', false], ['M12 17v3.5', false], ['M8.5 20.5h7', false]],
    Palette: [
      ['M12 3a9 9 0 0 0 0 18c1.1 0 1.8-.7 1.8-1.6c0-.5-.2-.9-.5-1.2c-.3-.3-.5-.7-.5-1.2c0-.9.8-1.7 1.7-1.7h2A4.5 4.5 0 0 0 21 10.8C21 6.5 17 3 12 3z', false],
      ['M6.2 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0', true],
      ['M8.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0', true],
      ['M13.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0', true]
    ],
    Grid: [['M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z', false], ['M15 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z', false], ['M5 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z', false], ['M15 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z', false]],
    Bell: [['M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15z', false], ['M10 20.5a2 2 0 0 0 4 0', false]],
    Face: [['M6.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0', true], ['M13.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0', true], ['M8.5 16a5 5 0 0 0 7 0', false]],
    Info: [[CIRCLE_9, false], ['M12 11v5.5', false], ['M10.9 7.8a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0', true]],
    Camera: [['M3.5 9A2 2 0 0 1 5.5 7h2.1l1.4-2.2a1 1 0 0 1 .85-.47h4.3a1 1 0 0 1 .85.47L16.4 7h2.1a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z', false], ['M8.5 13.2a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0', false]],
    Cursor: [['M5.5 4l13 5.8-5.6 1.8-2.3 5.7z', false], ['M13 11.7l5 5', false]],
    Square: [['M4.5 6.5A2 2 0 0 1 6.5 4.5h11a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2z', false]],
    ArrowUpRight: [['M6 18L18 6', false], ['M10.5 6H18v7.5', false]],
    Slash: [['M5.5 18.5L18.5 5.5', false]],
    Pen: [['M4 20l4.3-.9L19.1 8.3a1.8 1.8 0 0 0 0-2.5l-.9-.9a1.8 1.8 0 0 0-2.5 0L4.9 15.7z', false], ['M13.5 7.2l3.3 3.3', false]],
    Highlighter: [['M4.5 20h15', false], ['M9 14.5l6.8-6.8a1.5 1.5 0 0 1 2.1 0l1.4 1.4a1.5 1.5 0 0 1 0 2.1L12.5 18H8.2v-2.8z', false]],
    Type: [['M5.5 6.5V5h13v1.5', false], ['M12 5v14', false], ['M9 19h6', false]],
    Bubble: [['M4.5 6.5a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-6.8L6.5 19.5V16a2 2 0 0 1-2-2z', false]],
    Hash: [['M3.5 12a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0', false], ['M12.3 16V8.3l-2 1.4', false]],
    Blur: [
      ['M4.5 4.5h4.2v4.2H4.5z', true], ['M15.3 4.5h4.2v4.2h-4.2z', true], ['M9.9 9.9h4.2v4.2H9.9z', true],
      ['M4.5 15.3h4.2v4.2H4.5z', true], ['M15.3 15.3h4.2v4.2h-4.2z', true],
      ['M10.4 5h3.2v3.2h-3.2z', false], ['M5 10.4h3.2v3.2H5z', false], ['M15.8 10.4H19v3.2h-3.2z', false], ['M10.4 15.8h3.2V19h-3.2z', false]
    ],
    ScanText: [['M4 8.5V6a2 2 0 0 1 2-2h2.5', false], ['M15.5 4H18a2 2 0 0 1 2 2v2.5', false], ['M20 15.5V18a2 2 0 0 1-2 2h-2.5', false], ['M8.5 20H6a2 2 0 0 1-2-2v-2.5', false], ['M8 9h8', false], ['M8 12h8', false], ['M8 15h5', false]],
    Search: [['M4.5 11a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0', false], ['M15.7 15.7L20 20', false]],
    Cloud: [['M7 18h10a4 4 0 0 0 .8-7.9A5.5 5.5 0 0 0 7.2 8.7A3.5 3.5 0 0 0 7 18Z', false]],
    CloudRain: [['M17.5 15H7a4.5 4.5 0 0 1-.5-8.97A5.5 5.5 0 0 1 17 7.5a3.75 3.75 0 0 1 .5 7.5Z', false], ['M8 18v2.5', false], ['M12 18.5V21', false], ['M16 18v2.5', false]],
    Wind: [['M3 8h11a2.5 2.5 0 1 0-2.5-2.5', false], ['M3 12h15a2.5 2.5 0 1 1-2.5 2.5', false], ['M3 16h8a2 2 0 1 1-2 2', false]],
    Moon: [['M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5Z', false]],
    Activity: [['M3 12h4l2.5-6l4 12l2.5-6H21', false]],
    Video: [['M3 7a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z', false], ['M16 10l5-3v10l-5-3Z', false]],
    Shield: [['M12 3l7 3v5c0 5-3.2 8.5-7 10c-3.8-1.5-7-5-7-10V6l7-3z', false], ['M9 12l2.2 2.2L15.5 9.8', false]],
    Gear: [['M10.25 5.22L10.43 2.63A9.5 9.5 0 0 1 13.57 2.63L13.75 5.22A7 7 0 0 1 15.55 5.97L17.52 4.27A9.5 9.5 0 0 1 19.73 6.48L18.03 8.45A7 7 0 0 1 18.78 10.25L21.37 10.43A9.5 9.5 0 0 1 21.37 13.57L18.78 13.75A7 7 0 0 1 18.03 15.55L19.73 17.52A9.5 9.5 0 0 1 17.52 19.73L15.55 18.03A7 7 0 0 1 13.75 18.78L13.57 21.37A9.5 9.5 0 0 1 10.43 21.37L10.25 18.78A7 7 0 0 1 8.45 18.03L6.48 19.73A9.5 9.5 0 0 1 4.27 17.52L5.97 15.55A7 7 0 0 1 5.22 13.75L2.63 13.57A9.5 9.5 0 0 1 2.63 10.43L5.22 10.25A7 7 0 0 1 5.97 8.45L4.27 6.48A9.5 9.5 0 0 1 6.48 4.27L8.45 5.97A7 7 0 0 1 10.25 5.22Z', false], ['M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0', false]]
  };

  function iconSvg(name, size = 14) {
    const parts = ICONS[name] || [];
    const inner = parts.map(([d, isFill]) =>
      isFill
        ? `<path d="${d}" fill="currentColor"/>`
        : `<path d="${d}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>`
    ).join('');
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" aria-hidden="true">${inner}</svg>`;
  }

  /* Resting mascot faces derived from app/src/mascot.rs */
  function mascotFaceSvg(kind, w = 150, h = 30) {
    const white = 'rgba(255,255,255,0.96)';
    const earOuter = 'rgba(255,255,255,0.82)';
    const whisker = 'rgba(255,255,255,0.45)';
    const pupilInk = '#0B0F1A';
    const cx = 75;
    let body = '';

    if (kind === 'bolitas') {
      const cy = 14;
      [-1, 1].forEach((s) => {
        const ex = cx + s * 12;
        body += `<rect x="${ex - 5.3}" y="${cy - 5.3}" width="10.6" height="10.6" rx="5.3" fill="${white}"/>`;
        body += `<circle cx="${ex + 0.7}" cy="${cy + 0.5}" r="2.4" fill="#000"/>`;
        body += `<rect x="${cx + s * 23 - 2.7}" y="${cy + 6 - 1.5}" width="5.4" height="3" rx="1.5" fill="#FF7A59" opacity="0.85"/>`;
      });
    } else if (kind === 'neko') {
      const cy = 15.2;
      [-1, 1].forEach((s) => {
        const ex = cx + s * 12;
        const earX = ex + s * 4.5;
        body += `<path d="M${earX - s * 3.8} ${cy - 6.8} L${earX + s * 0.8} ${cy - 11.2} L${earX + s * 3.8} ${cy - 6.4}" fill="none" stroke="${earOuter}" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>`;
        body += `<circle cx="${earX + s * 0.2}" cy="${cy - 8.4}" r="1.3" fill="#F472B6" opacity="0.65"/>`;
        body += `<rect x="${ex - 4.9}" y="${cy - 4.4}" width="9.8" height="8.8" rx="4.4" fill="${white}"/>`;
        body += `<rect x="${ex - 1.1}" y="${cy - 2.4}" width="2.2" height="5.2" rx="1.1" fill="${pupilInk}"/>`;
        body += `<line x1="${cx + s * 21.5}" y1="${cy + 2.2}" x2="${cx + s * 28.5}" y2="${cy + 1.0}" stroke="${whisker}" stroke-width="1" stroke-linecap="round"/>`;
        body += `<line x1="${cx + s * 21.5}" y1="${cy + 4.4}" x2="${cx + s * 28.0}" y2="${cy + 5.2}" stroke="${whisker}" stroke-width="1" stroke-linecap="round"/>`;
        body += `<rect x="${cx + s * 19.5 - 2.5}" y="${cy + 6 - 1.3}" width="5" height="2.6" rx="1.3" fill="#F472B6" opacity="0.72"/>`;
      });
      body += `<circle cx="${cx}" cy="${cy + 3.2}" r="1.4" fill="#F472B6"/>`;
    } else if (kind === 'pixel') {
      const cy = 14.5;
      [-1, 1].forEach((s) => {
        const ex = cx + s * 12;
        body += `<circle cx="${ex}" cy="${cy}" r="8" fill="#22D3EE" opacity="0.22"/>`;
        body += `<rect x="${ex - 4.5}" y="${cy - 4.5}" width="9" height="9" rx="2.2" fill="#22D3EE"/>`;
        body += `<rect x="${ex - 3.0}" y="${cy - 2.7}" width="3.6" height="1.5" rx="0.75" fill="#fff" opacity="0.72"/>`;
        body += `<rect x="${cx + s * 22.5 - 2}" y="${cy + 5.8 - 1.1}" width="4" height="2.2" rx="1.1" fill="#A855F7" opacity="0.85"/>`;
      });
    } else if (kind === 'kitsune') {
      const cy = 15.4;
      [-1, 1].forEach((s) => {
        const ex = cx + s * 12.2;
        const earBase = cx + s * 17.5;
        body += `<path d="M${earBase - s * 3.6} ${cy - 6.2} L${earBase + s * 5.2} ${cy - 11.4} L${earBase + s * 4.4} ${cy - 4.8}" fill="none" stroke="#FDE68A" stroke-width="1.4" opacity="0.85" stroke-linecap="round" stroke-linejoin="round"/>`;
        body += `<line x1="${earBase - s * 1.1}" y1="${cy - 6.8}" x2="${earBase + s * 3.2}" y2="${cy - 9.4}" stroke="#FF9F0A" stroke-width="1.2" opacity="0.7" stroke-linecap="round"/>`;
        body += `<rect x="${ex - 5.3}" y="${cy - 4.8}" width="10.6" height="9.6" rx="4.8" fill="#FBBF24"/>`;
        body += `<circle cx="${ex}" cy="${cy + 0.4}" r="2.3" fill="${pupilInk}"/>`;
        body += `<circle cx="${ex - 0.9}" cy="${cy - 1.1}" r="0.9" fill="#fff" opacity="0.92"/>`;
        body += `<rect x="${cx + s * 22.5 - 2.7}" y="${cy + 5.6 - 1.4}" width="5.4" height="2.8" rx="1.4" fill="#FF9F0A" opacity="0.78"/>`;
      });
      body += `<circle cx="${cx}" cy="${cy + 3.5}" r="1.3" fill="#FDBA74"/>`;
    } else {
      const cy = 14.2;
      [-1, 1].forEach((s) => {
        const ex = cx + s * 12.5;
        body += `<rect x="${ex - 5.8}" y="${cy - 5.8}" width="11.6" height="11.6" rx="5.8" fill="${white}"/>`;
        body += `<circle cx="${ex}" cy="${cy + 0.2}" r="3.6" fill="${pupilInk}"/>`;
        body += `<circle cx="${ex - 1.3}" cy="${cy - 1.2}" r="1.5" fill="${white}" opacity="0.96"/>`;
        body += `<circle cx="${ex + 1.3}" cy="${cy + 1.5}" r="0.8" fill="${white}" opacity="0.9"/>`;
        body += `<rect x="${cx + s * 23 - 3}" y="${cy + 6.2 - 1.6}" width="6" height="3.2" rx="1.6" fill="#FDA4AF" opacity="0.88"/>`;
      });
      body += `<path d="M${cx - 2.2} ${cy + 3.8} A2.6 2.6 0 0 0 ${cx + 2.2} ${cy + 3.8}" fill="none" stroke="${white}" stroke-width="1.2" opacity="0.85" stroke-linecap="round"/>`;
    }

    return `<svg width="${w}" height="${h}" viewBox="0 0 150 30" aria-hidden="true">${body}</svg>`;
  }

  function ringSvg(pct, color, size = 16, stroke = 2.2) {
    const r = (size - stroke) / 2;
    const c = 2 * Math.PI * r;
    const dash = (Math.max(0, Math.min(100, pct)) / 100) * c;
    return `<svg class="ring-svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}" aria-hidden="true">
      <circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="${color}" stroke-opacity="0.28" stroke-width="${stroke}"/>
      <circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="${color}" stroke-width="${stroke}" stroke-linecap="round" stroke-dasharray="${dash.toFixed(1)} ${c.toFixed(1)}"/>
    </svg>`;
  }

  const MINI_QR_SVG = `<svg width="100%" height="100%" viewBox="0 0 21 21" fill="#000" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
    <rect x="0" y="0" width="7" height="7" rx="1"/><rect x="1" y="1" width="5" height="5" fill="#fff"/><rect x="2" y="2" width="3" height="3"/>
    <rect x="14" y="0" width="7" height="7" rx="1"/><rect x="15" y="1" width="5" height="5" fill="#fff"/><rect x="16" y="2" width="3" height="3"/>
    <rect x="0" y="14" width="7" height="7" rx="1"/><rect x="1" y="15" width="5" height="5" fill="#fff"/><rect x="2" y="16" width="3" height="3"/>
    <rect x="9" y="1" width="1.6" height="1.6"/><rect x="11" y="3" width="1.6" height="1.6"/><rect x="9" y="5" width="2" height="2"/>
    <rect x="2" y="9" width="2" height="2"/><rect x="6" y="9" width="2" height="1.6"/><rect x="9" y="9" width="3" height="3"/>
    <rect x="14" y="9" width="2" height="2"/><rect x="18" y="9" width="2" height="2"/><rect x="10" y="14" width="2" height="2"/>
    <rect x="14" y="13" width="2" height="2"/><rect x="17" y="15" width="2" height="2"/><rect x="12" y="18" width="2" height="2"/>
    <rect x="16" y="19" width="4" height="2"/><rect x="9" y="17" width="1.8" height="3"/><rect x="19" y="12" width="2" height="2"/>
  </svg>`;

  const I18N = {
    vi: {
      page_title: 'NotchNeik — Thanh Notch sống động và đa năng cho Windows 10/11',
      nav_notch: 'Thanh Notch', nav_musichub: 'Music Hub', nav_pages: 'Tiện ích', nav_windows: 'Cửa sổ', nav_download: 'Tải xuống', nav_cta: 'Tải miễn phí',
      hero_badge_rest: 'Miễn phí & Mã nguồn mở · Windows 10 & 11',
      hero_title: 'Thanh Notch sống động và đa năng cho Windows',
      hero_subtitle: 'Gói gọn lời bài hát karaoke, trình nghe nhạc Music Hub, quay video màn hình MP4, đọc chữ từ ảnh chụp, lịch biểu và chia sẻ tệp qua mã QR ngay ở cạnh trên màn hình. Siêu nhẹ máy và tự động ẩn khi xem phim hay chơi game toàn màn hình.',
      hero_cta_x64: 'Tải cho Windows (64-bit)', hero_cta_arm64: 'Tải cho Windows ARM', hero_cta_github: 'Xem trên GitHub',
      hero_cap: 'Chế độ mở rộng kèm lời bài hát song ngữ và thanh dock nổi tách rời phía dưới',

      song_title: 'Mưa Khuya', song_artist: 'Hải Đăng · Indie Chill', song_artist_short: 'Hải Đăng',
      ly_l1: 'Phố đã lên đèn từ bao giờ', ly_l2: 'Gió khẽ lùa qua ô cửa nhỏ', ly_trans: 'A gentle breeze slips through the pane', ly_l3: 'Mình ngồi nghe mưa rơi thật khẽ',
      tab_music: 'Nhạc',

      st_eyebrow: 'THANH NOTCH LINH HOẠT', st_title: 'Một thanh Notch, biến hóa linh hoạt mọi lúc',
      st_desc: 'Gọn gàng khi bạn đang làm việc, sinh động khi nghe nhạc và đáng yêu ngay cả lúc nghỉ ngơi.',
      st_a_title: 'Khi nghỉ cùng 5 linh vật',
      st_a_desc: 'Khi không bận việc, một trong 5 người bạn nhỏ sẽ sống ngay bên trong thanh Notch và mỉm cười khi bạn chạm vào vuốt ve.',
      st_b_title: 'Khi thu gọn thông minh',
      st_b_desc: 'Vẫn hiển thị gọn gàng lời bài hát đang phát, đồng hồ kèm Lịch Âm Việt Nam, mức pin và trạng thái quay màn hình.',
      closed_lunar: 'CN, 28 Thg 12 (20/11 ÂL) · 22:08', closed_rec: 'Đang quay',
      st_c_title: '2 kiểu dáng & 5 phong cách kính',
      st_c_desc: 'Chọn kiểu gắn mép màn hình hoặc viên thuốc nổi, kết hợp 5 chất liệu mặt kính hợp với mọi hình nền Windows.',
      shape_classic: 'Notch cổ điển', shape_floating: 'Viên thuốc nổi',
      look_classic: 'Cổ điển', look_smoke: 'Khói', look_frost: 'Kính mờ', look_liquid: 'Kính lỏng', look_light: 'Sáng',

      mh_title: 'NotchNeik Music Hub — Nghe nhạc trực tuyến trọn vẹn',
      mh_desc: 'Cửa sổ nghe nhạc riêng đồng bộ liền mạch với thanh Notch, gom gọn YouTube Music, Spotify và nhạc trên máy vào một nơi thật thoáng đãng.',
      mh_theme_dark: 'Giao diện tối', mh_theme_light: 'Giao diện sáng',
      mh_search: 'Tìm kiếm', mh_queue: 'Danh sách phát',
      mh_now_title: 'Mưa Khuya', mh_now_artist: 'Hải Đăng và Minh Anh',
      mh_cf_cover_top: 'MƯA', mh_cf_cover_bot: 'KHUYA', mh_cf_playing: 'Đang phát',
      mh_recent: 'Nghe gần đây', mh_see_all: 'Xem hết',
      mh_greeting: 'Nắng chiều êm ả • Chúc mọi việc suôn sẻ', mh_playing_sub: 'Đang phát Mưa Khuya',
      mh_c1: 'V-Pop Thịnh Hành', mh_c2: 'Chill Việt', mh_c3: 'Lofi Tập Trung', mh_c4: 'Acoustic Mộc', mh_c5: 'Ballad Sâu Lắng', mh_c10: 'C-Pop / Nhạc Hoa',
      mh_play_all: 'Phát tất cả', mh_top_title: 'Nghe nhiều nhất',
      mh_v1_t: 'Giai Điệu Mùa Thu', mh_v1_s: 'Quốc Bảo',
      mh_v2_t: 'Khúc Hát Ven Sông', mh_v2_s: 'Trung Kiên',
      mh_v3_t: 'Có Em Bên Cạnh', mh_v3_s: 'Hoài Nam',
      mh_v4_t: 'Phố Cũ Ngày Xưa', mh_v4_s: 'Đức Anh',
      mh_v5_t: 'Hoàng Hôn Tím Nhẹ', mh_v5_s: 'Khánh Linh, An Nhi',
      mh_v6_t: 'Từng Là Thanh Xuân', mh_v6_s: 'Phương Vy',
      mh_v7_t: 'Chuyến Xe Hoàng Hôn', mh_v7_s: 'Tuấn Minh, Hà My',
      mh_v8_t: 'Xuân Về Ấm Áp', mh_v8_s: 'Nhóm Gió Mới',
      mh_top1_s: 'Tuấn Minh, Hà My · Single', mh_top2_t: 'Chuyến Tàu Sớm', mh_top2_s: 'Khôi và Thảo Nhi · Đĩa đơn',
      mh_top6_t: 'Nắng Sớm Qua Thềm', mh_top6_s: 'Lan Anh, Gia Bảo', mh_top7_t: 'Chờ Một Cơn Mưa', mh_top7_s: 'Minh Quân, Thảo Vy',
      mh_f1_t: 'YouTube Music, Spotify & Nhạc trên máy', mh_f1_d: 'Tìm kiếm, khám phá theo tâm trạng và nghe lại thư viện cá nhân ngay trong một cửa sổ gọn gàng.',
      mh_f2_t: 'Nhập playlist & Lời karaoke toàn màn hình', mh_f2_d: 'Dán link playlist từ nhiều nền tảng để nghe ngay, kèm trang lời bài hát karaoke sắc nét và nhận diện nhạc nhanh.',
      mh_f3_t: 'Chế độ Sáng / Tối & Chủ đề Tết', mh_f3_d: 'Chuyển đổi nền Sáng/Tối mượt mà theo sở thích và bật sẵn chủ đề Tết ấm áp với sắc hoa đào, hoa mai.',

      pg_eyebrow: 'TIỆN ÍCH TRÊN NOTCH', pg_title: 'Tiện ích hằng ngày gói gọn ngay trên thanh Notch',
      pg_desc: 'Chỉ cần rê chuột lên cạnh trên màn hình để hẹn giờ tập trung, nhắc uống nước, gửi tệp sang điện thoại hay xem nhanh pin tai nghe.',
      pomo_sub: 'Tập trung · 1 trên 4', pomo_break: 'Nghỉ ngắn', pomo_focus: 'Tập trung', water_rem: 'Nhắc mỗi 60 phút',
      pg1_t: 'Pomodoro & Nhắc uống nước', pg1_d: 'Giữ nhịp làm việc tập trung theo từng chu kỳ và nhắc bạn uống nước đều đặn kèm biểu đồ lượng nước trong ngày.',
      shelf_t: 'Kệ tệp', shelf_cnt: '4 mục', shelf_folder: 'Tài liệu dự án', lan_stop: 'Dừng', lan_cap: 'Quét bằng điện thoại', lan_wifi: 'Chung mạng Wi-Fi',
      pg2_t: 'Kệ tệp & Gửi tệp qua mã QR', pg2_d: 'Gom tạm các tài liệu đang làm dở vào một chỗ và gửi nhanh sang điện thoại chung Wi-Fi chỉ với một lần quét mã QR.',
      clip_hist: 'Nhớ tạm', clip_notes: 'Ghi chú', clip_img: 'Ảnh · 1420×800', clip_txt: 'Họp nhóm thiết kế lúc 15:00 chiều nay', clip_note_sample: 'Ghi chú ghim: Ý tưởng bài thuyết trình thứ Hai',
      pg3_t: 'Lịch sử sao chép & Ghi chú nhanh', pg3_d: 'Xem lại văn bản và ảnh vừa sao chép để kéo thả sang ứng dụng khác; tự động bỏ qua mật khẩu từ trình quản lý mật khẩu.',
      w_weather: 'Thời tiết', w_cond: 'Ít mây', w_lunar: 'Lịch Âm', w_lunar_val: '20/11 ÂL', w_lunar_sub: '28 Thg 12 · 2026', hud_caps: 'Đã bật Caps Lock',
      pg4_t: 'Tổng quan, Pin Bluetooth & Thông báo gọn', pg4_d: 'Xem nhanh Thời tiết, Lịch Âm Việt Nam, mức pin tai nghe/chuột/tay cầm cùng thanh âm lượng, độ sáng và báo Caps Lock tinh tế.',

      win_eyebrow: 'CỬA SỔ CHUYÊN BIỆT', win_title: 'Các cửa sổ chuyên biệt khi bạn cần nhiều không gian hơn',
      win_desc: 'Từ quay chụp màn hình, lập kế hoạch tháng cho đến tùy biến giao diện — mỗi cửa sổ đều gọn đẹp và đồng nhất.',

      cap_ocr_btn: 'Đọc chữ', cap_annot: 'Chú thích tiếng Việt', cap_ocr_title: 'Văn bản trích xuất',
      cap_ocr_sample: 'Họp tổng kết dự án vào 09:30 thứ Hai tại phòng sáng tạo.', cap_mosaic: 'Ô vuông', cap_blur: 'Mờ mịn', rec_stop: 'Dừng & lưu',
      w1_eye: 'CHỤP & QUAY MÀN HÌNH', w1_title: 'Chụp ảnh, chú thích tiếng Việt, đọc chữ & quay MP4',
      w1_desc: 'Đầy đủ công cụ vẽ, làm mờ thông tin nhạy cảm và đọc chữ từ ảnh ngay trên máy mà không cần mở thêm ứng dụng khác.',
      w1_b1: 'Quay video MP4 30 / 60 FPS kèm âm thanh máy tính và micro',
      w1_b2: 'Thanh công cụ 2 tầng: khung, mũi tên, bút vẽ, chèn chữ, làm mờ',
      w1_b3: 'Đọc chữ tiếng Việt từ ảnh hoàn toàn ngoại tuyến, tự gửi lên Kệ tệp',

      pl_month: 'Tháng 12, 2026', pl_today: 'Hôm nay', pl_tab_month: 'Tháng', pl_tab_week: '7 ngày tới',
      pl_day_hdr: 'Thứ Hai, 28 Thg 12', pl_nodate: 'Chưa có ngày',
      pl_t1: 'Gửi báo cáo tuần cho nhóm', pl_t2: 'Kiểm tra pin tai nghe trước giờ họp', pl_t3: 'Chuyển ảnh sang điện thoại qua QR', pl_t4: 'Lên ý tưởng bài thuyết trình mới',
      w2_eye: 'LỊCH BIỂU & CÔNG VIỆC', w2_title: 'Quản lý lịch trình tháng & 7 ngày tới kèm Lịch Âm',
      w2_desc: 'Mở rộng thanh Notch thành cửa sổ lập kế hoạch rộng rãi để sắp xếp công việc theo ngày, đặt lặp lại và xem Lịch Âm Việt Nam ngay trên từng ô lịch.',
      w2_b1: 'Kéo thả công việc sang ngày khác để dời lịch tức thì',
      w2_b2: 'Phân loại màu sắc rõ ràng cho từng danh sách công việc',
      w2_b3: 'Chuyển nhanh giữa xem cả tháng và lịch trình 7 ngày tới',

      st_search: 'Tìm cài đặt… (Ctrl+F)', sn_1: 'Chung', sn_2: 'Giao diện', sn_3: 'Tiện ích & Lịch Âm', sn_4: 'Thông báo và HUD',
      sn_5: 'Thiết bị', sn_6: 'Linh vật', sn_7: 'Nhạc & video', sn_8: 'Uống nước', sn_9: 'Công việc', sn_10: 'Quay/Chụp màn hình', sn_11: 'Giới thiệu',
      st_shape_hdr: 'Hình dáng & kiểu dáng', st_c_sub: 'Dính cạnh trên', st_f_sub: 'Bo tròn 4 góc',
      st_t1: 'Tự ẩn khi toàn màn hình', st_t1_d: 'Không che khuất khi xem phim hoặc chơi game',
      st_t2: 'Khởi động cùng Windows', st_t2_d: 'Sẵn sàng ngay khi bạn mở máy',
      w3_eye: 'CÀI ĐẶT TRỰC QUAN', w3_title: 'Tùy biến mọi chi tiết theo gu riêng của bạn',
      w3_desc: 'Giao diện Cài đặt gọn gàng theo phong cách Windows 11, tự động đổi Sáng/Tối theo hệ thống và hỗ trợ tìm nhanh mọi tùy chọn.',
      w3_b1: '12 mục phân loại rõ ràng, nhấn Ctrl + F để tìm kiếm tức thì',
      w3_b2: 'Tùy chọn bật/tắt từng trang tiện ích, linh vật và Lịch Âm',
      w3_b3: 'Hỗ trợ song ngữ Tiếng Việt & English cùng kiểm tra bản mới',

      wx_city: 'Hà Nội', wx_date: '·  Thứ Tư, 30/12', wx_clear: 'Trời quang', wx_hl: 'C:25° · T:12°', wx_feels: 'Cảm giác 19°',
      wx_daylight: 'Ánh sáng ban ngày', wx_sunrise: 'Bình minh', wx_sunset: 'Hoàng hôn',
      wx_humidity: 'Độ ẩm', wx_wind: 'Gió', wx_wind_lbl: 'Gió nhẹ',
      wx_uv: 'Chỉ số UV', wx_uv_lbl: 'Trung bình', wx_pressure: 'Áp suất', wx_pres_lbl: 'Ổn định',
      wx_hourly: 'Dự báo theo giờ', wx_now: 'Bây giờ', wx_daily: 'Dự báo 7 ngày tới', wx_today: 'Hôm nay',
      wx_d2: 'T5 · 31/12', wx_d3: 'T6 · 01/01', wx_d4: 'T7 · 02/01', wx_d5: 'CN · 03/01', wx_d6: 'T2 · 04/01', wx_d7: 'T3 · 05/01',
      w4_eye: 'CHI TIẾT THỜI TIẾT', w4_title: 'Dự báo thời tiết trực quan theo giờ & 7 ngày tới',
      w4_desc: 'Bấm thẳng vào ô Thời tiết trên thanh Notch để mở rộng xem biểu đồ nhiệt độ, chất lượng không khí và lịch nắng mưa cả tuần.',
      w4_b1: 'Biểu đồ đường nhiệt độ 8 giờ tới cùng dải nhiệt 7 ngày dễ nhìn',
      w4_b2: 'Theo dõi đầy đủ độ ẩm, sức gió, chỉ số UV, áp suất và giờ bình minh / hoàng hôn',
      w4_b3: 'Tự đổi khung cảnh khí quyển theo nắng, mưa, mây hay đêm quang',

      sc_eyebrow: 'THAO TÁC & SỰ AN TÂM', sc_title: 'Dùng mượt ngay từ phút đầu tiên',
      sc_desc: 'Các phím tắt và cử chỉ đều trực quan, có thể đổi lại dễ dàng trong cửa sổ Cài đặt.',
      sc1_k: 'Rê chuột / Nhấp', sc1_v: 'Mở thanh điều khiển từ Notch thu gọn.',
      sc2_k: 'Nhấp đúp khoảng trống', sc2_v: 'Ghim hoặc bỏ ghim giữ thanh Notch luôn mở.',
      sc3_k: 'Kéo chuột trái', sc3_v: 'Di chuyển tự do vị trí thanh Notch trên màn hình.',
      sc4_v: 'Chụp màn hình (ẩn Notch) — phím tắt mặc định.',
      sc5_v: 'Chụp màn hình (kèm Notch) — phím tắt mặc định.',
      sc6_v: 'Tìm kiếm nhanh tùy chọn trong cửa sổ Cài đặt.',

      tr1_t: 'Tự ẩn khi xem phim & chơi game', tr1_d: 'Tự động nhường chỗ khi bạn mở video, thuyết trình hay trò chơi toàn màn hình.',
      tr2_t: 'Nhẹ nhàng cho PC & laptop', tr2_d: 'Khởi động tức thì, chạy êm ái cả ngày mà không làm chậm máy hay hao pin.',
      tr3_t: 'Dữ liệu lưu ngay trên máy', tr3_d: 'Công việc, ghi chú và cài đặt của bạn luôn nằm trên máy tính, không theo dõi người dùng.',
      tr4_t: 'Tự động bỏ qua mật khẩu', tr4_d: 'Lịch sử sao chép tự nhận biết và không lưu lại mật khẩu nhạy cảm của bạn.',

      dl_eyebrow: 'TẢI XUỐNG MIỄN PHÍ', dl_title: 'Bắt đầu sử dụng chỉ trong vài giây',
      dl_desc: 'Hoàn toàn miễn phí cho Windows 10 và Windows 11. Không quảng cáo, không cần cài đặt phức tạp và hỗ trợ kiểm tra bản mới ngay trong phần Cài đặt.',
      dl_recommended: 'Khuyên dùng', dl_x64_sub: 'Phổ biến nhất · Intel / AMD',
      dl_x64_title: 'Dành cho hầu hết máy tính Windows', dl_x64_note: 'Phù hợp với đại đa số PC và laptop Windows 10/11 hiện nay. Chỉ cần tải về, giải nén là mở dùng ngay.',
      dl_btn_x64: 'Tải xuống cho Windows (64-bit)',
      dl_arm_sub: 'Snapdragon / Surface ARM', dl_arm_badge: 'Tối ưu pin',
      dl_arm_title: 'Dành cho laptop Windows chip ARM', dl_arm_note: 'Phiên bản tối ưu riêng cho các dòng laptop mỏng nhẹ dùng chip Snapdragon X, Copilot+ PC và Surface Pro ARM.',
      dl_btn_arm64: 'Tải xuống cho Windows ARM',
      qs_title: '3 bước đơn giản để bắt đầu',
      qs1_t: 'Tải về & giải nén', qs1_d: 'Tải phiên bản phù hợp với máy của bạn ở trên và giải nén vào thư mục bất kỳ.',
      qs2_t: 'Mở NotchNeik', qs2_d: 'Nhấp đúp vào ứng dụng — thanh Notch sẽ xuất hiện ngay ở cạnh trên màn hình mà không cần cài đặt.',
      qs3_t: 'Tùy chỉnh theo ý thích', qs3_d: 'Chọn phong cách kính, linh vật yêu thích và bật khởi động cùng Windows trong mục Cài đặt.',
      dl_oss_note: 'NotchNeik là phần mềm miễn phí và mã nguồn mở.', dl_oss_link: 'Tìm hiểu thêm trên GitHub →',
      footer_desc: 'Thanh Notch sống động, gọn nhẹ và đa năng cho Windows 10 & 11. Miễn phí và mã nguồn mở.',
      footer_built: 'Thiết kế dành riêng cho người dùng Windows 10 & 11'
    },
    en: {
      page_title: 'NotchNeik — Living, all-in-one Notch for Windows 10/11',
      nav_notch: 'The Notch', nav_musichub: 'Music Hub', nav_pages: 'Utilities', nav_windows: 'Windows', nav_download: 'Download', nav_cta: 'Get it free',
      hero_badge_rest: 'Free & Open Source · Windows 10 & 11',
      hero_title: 'A living, all-in-one Notch for Windows',
      hero_subtitle: 'Keep karaoke lyrics, the built-in Music Hub, MP4 screen recording, offline text reading, your planner, and QR file sharing right at the top of your screen. Ultra-light and auto-hides for fullscreen movies and games.',
      hero_cta_x64: 'Download for Windows (64-bit)', hero_cta_arm64: 'Download for Windows ARM', hero_cta_github: 'View on GitHub',
      hero_cap: 'Expanded split-lyrics mode with the detached floating dock underneath',

      song_title: 'Midnight Rain', song_artist: 'Velvet Echo · Indie Chill', song_artist_short: 'Velvet Echo',
      ly_l1: 'City lights are fading slow', ly_l2: 'Raindrops tapping on the glass', ly_trans: 'Từng giọt mưa khẽ gõ khung cửa', ly_l3: 'We got nowhere left to go',
      tab_music: 'Music',

      st_eyebrow: 'ADAPTIVE NOTCH', st_title: 'One Notch that adapts to every moment',
      st_desc: 'Stays calm while you work, comes alive when music plays, and keeps you company while idle.',
      st_a_title: 'Resting with 5 mascots',
      st_a_desc: 'When nothing is urgent, one of 5 little companions lives inside the Notch and smiles whenever you pet it.',
      st_b_title: 'Smart closed bar',
      st_b_desc: 'Glance at live lyrics, clock with Vietnamese Lunar date, battery level, or active recording status at a look.',
      closed_lunar: 'Sun, 28 Dec (20/11 Lunar) · 22:08', closed_rec: 'Recording',
      st_c_title: '2 shapes & 5 glass styles',
      st_c_desc: 'Pick the top-edge Notch or a floating pill, paired with 5 sleek glass styles for any wallpaper.',
      shape_classic: 'Classic Notch', shape_floating: 'Floating Pill',
      look_classic: 'Classic', look_smoke: 'Smoke', look_frost: 'Frost', look_liquid: 'Liquid', look_light: 'Light',

      mh_title: 'NotchNeik Music Hub — Your full music space',
      mh_desc: 'A dedicated music window synced seamlessly with the Notch, bringing YouTube Music, Spotify, and local tracks together in one clean place.',
      mh_theme_dark: 'Dark mode', mh_theme_light: 'Light mode',
      mh_search: 'Search', mh_queue: 'Up Next',
      mh_now_title: 'Midnight Rain', mh_now_artist: 'Daniel Vo & Mia Tran',
      mh_cf_cover_top: 'NIGHT', mh_cf_cover_bot: 'RAIN', mh_cf_playing: 'Playing',
      mh_recent: 'Recently played', mh_see_all: 'See all',
      mh_greeting: 'Soft afternoon glow • Wishing you a smooth day', mh_playing_sub: 'Playing Midnight Rain',
      mh_c1: 'V-Pop Hits', mh_c2: 'Viet Chill', mh_c3: 'Focus Lofi', mh_c4: 'Acoustic', mh_c5: 'Ballads', mh_c10: 'C-Pop Hits',
      mh_play_all: 'Play all', mh_top_title: 'Most played',
      mh_v1_t: 'Autumn Echoes', mh_v1_s: 'Owen Nguyen',
      mh_v2_t: 'Riverside Melody', mh_v2_s: 'Liam Tran',
      mh_v3_t: 'Right By My Side', mh_v3_s: 'Noah Pham',
      mh_v4_t: 'Quiet Old Street', mh_v4_s: 'Evan Le',
      mh_v5_t: 'Violet Sunset Glow', mh_v5_s: 'Lana Rose, Maya',
      mh_v6_t: 'Golden Youth Days', mh_v6_s: 'Chloe Vu',
      mh_v7_t: 'Sunset Bus Home', mh_v7_s: 'Lucas Ho, Hannah',
      mh_v8_t: 'Warm Spring Breeze', mh_v8_s: 'New Breeze Band',
      mh_top1_s: 'Lucas Ho, Hannah · Single', mh_top2_t: 'Early Morning Train', mh_top2_s: 'Kai & Sofia · Single',
      mh_top6_t: 'Sun Through the Window', mh_top6_s: 'Grace Le, Leo', mh_top7_t: 'Waiting for the Rain', mh_top7_s: 'Ethan Park, Mia',
      mh_f1_t: 'YouTube Music, Spotify & Local files', mh_f1_d: 'Search songs, browse by mood, and revisit your personal library from one airy window.',
      mh_f2_t: 'Playlist import & fullscreen karaoke', mh_f2_d: 'Paste playlist links from popular platforms and enjoy crisp synced lyrics with quick song recognition.',
      mh_f3_t: 'Light / Dark modes & Tet theme', mh_f3_d: 'Switch effortlessly between Light and Dark looks, or enjoy a festive Lunar New Year theme.',

      pg_eyebrow: 'EVERYDAY UTILITIES', pg_title: 'Daily tools tucked neatly inside the Notch',
      pg_desc: 'Simply hover the top edge for focus timers, water reminders, phone file sharing, and Bluetooth battery checks.',
      pomo_sub: 'Focus · 1 of 4', pomo_break: 'Short break', pomo_focus: 'Focus', water_rem: 'Every 60 min',
      pg1_t: 'Pomodoro & Water reminders', pg1_d: 'Stay focused with simple work/break cycles and track your daily water intake with hourly bars.',
      shelf_t: 'Shelf', shelf_cnt: '4 items', shelf_folder: 'Project Docs', lan_stop: 'Stop', lan_cap: 'Scan with your phone', lan_wifi: 'Same Wi-Fi network',
      pg2_t: 'File Shelf & QR sharing', pg2_d: 'Park files you are working on in one spot and send them straight to your phone over Wi-Fi via QR code.',
      clip_hist: 'Clipboard', clip_notes: 'Notes', clip_img: 'Image · 1420×800', clip_txt: 'Design sync meeting at 3:00 PM today', clip_note_sample: 'Pinned note: Monday presentation ideas',
      pg3_t: 'Clipboard history & quick notes', pg3_d: 'Revisit copied text and images to drag into other apps, while automatically skipping passwords.',
      w_weather: 'Weather', w_cond: 'Partly Cloudy', w_lunar: 'Lunar', w_lunar_val: '20/11 Lunar', w_lunar_sub: '28 Dec · 2026', hud_caps: 'Caps Lock on',
      pg4_t: 'Dashboard, Bluetooth & clean HUD', pg4_d: 'Check weather, Lunar Calendar, headset/mouse/controller batteries, plus sleek volume, brightness, and Caps Lock bars.',

      win_eyebrow: 'DEDICATED WINDOWS', win_title: 'Dedicated windows when you need extra room',
      win_desc: 'From capturing your screen to planning your month or tuning preferences — every window feels clean and unified.',

      cap_ocr_btn: 'Read text', cap_annot: 'Vietnamese annotation', cap_ocr_title: 'Extracted text',
      cap_ocr_sample: 'Project wrap-up meeting at 09:30 AM Monday in the studio.', cap_mosaic: 'Mosaic', cap_blur: 'Blur', rec_stop: 'Stop & save',
      w1_eye: 'CAPTURE & RECORD', w1_title: 'Screenshots, annotations, text reader & MP4 video',
      w1_desc: 'Everything you need to mark up screenshots, hide sensitive details, copy text from images, and record smooth videos.',
      w1_b1: 'Record 30 / 60 FPS MP4 videos with system audio and microphone',
      w1_b2: 'Two-row dark glass toolbar with shapes, arrows, pen, text, and blur',
      w1_b3: 'Offline text extraction from screenshots with automatic Shelf drop',

      pl_month: 'December 2026', pl_today: 'Today', pl_tab_month: 'Month', pl_tab_week: 'Next 7 days',
      pl_day_hdr: 'Monday, 28 Dec', pl_nodate: 'No date',
      pl_t1: 'Send weekly report to team', pl_t2: 'Check headset battery before meeting', pl_t3: 'Send photos to phone via QR', pl_t4: 'Draft new presentation outline',
      w2_eye: 'PLANNER & TASKS', w2_title: 'Month & 7-day planner with Lunar dates',
      w2_desc: 'Expand the Notch into a calm planner to organize daily tasks, set repeats, and view Lunar dates right inside each day cell.',
      w2_b1: 'Drag tasks onto another day to reschedule immediately',
      w2_b2: 'Color-coded task lists to keep everything easy to scan',
      w2_b3: 'Flip seamlessly between Month view and Next 7 days',

      st_search: 'Search settings… (Ctrl+F)', sn_1: 'General', sn_2: 'Appearance', sn_3: 'Widgets & Lunar', sn_4: 'Notifications & HUD',
      sn_5: 'Devices', sn_6: 'Mascot', sn_7: 'Music & video', sn_8: 'Water', sn_9: 'Tasks', sn_10: 'Capture & Record', sn_11: 'About',
      st_shape_hdr: 'Shape & style', st_c_sub: 'Top edge', st_f_sub: 'Rounded corners',
      st_t1: 'Auto-hide in fullscreen', st_t1_d: 'Stays out of sight during movies and games',
      st_t2: 'Start with Windows', st_t2_d: 'Ready as soon as your PC turns on',
      w3_eye: 'CLEAN SETTINGS', w3_title: 'Tailor every detail to fit your setup',
      w3_desc: 'A crisp Windows 11-inspired Settings window that adapts to Light/Dark mode and lets you search any option fast.',
      w3_b1: '12 neatly grouped sections with instant Ctrl + F search',
      w3_b2: 'Toggle individual utility pages, mascots, and Lunar dates',
      w3_b3: 'Full English & Vietnamese support with built-in update checks',

      wx_city: 'Hanoi', wx_date: '·  Wednesday, 30/12', wx_clear: 'Clear sky', wx_hl: 'H:25° · L:12°', wx_feels: 'Feels like 19°',
      wx_daylight: 'Daylight', wx_sunrise: 'Sunrise', wx_sunset: 'Sunset',
      wx_humidity: 'Humidity', wx_wind: 'Wind', wx_wind_lbl: 'Light breeze',
      wx_uv: 'UV Index', wx_uv_lbl: 'Moderate', wx_pressure: 'Pressure', wx_pres_lbl: 'Normal',
      wx_hourly: 'Hourly forecast', wx_now: 'Now', wx_daily: '7-day forecast', wx_today: 'Today',
      wx_d2: 'Thu · 31/12', wx_d3: 'Fri · 01/01', wx_d4: 'Sat · 02/01', wx_d5: 'Sun · 03/01', wx_d6: 'Mon · 04/01', wx_d7: 'Tue · 05/01',
      w4_eye: 'DETAILED WEATHER', w4_title: 'Visual hourly & 7-day weather forecasts',
      w4_desc: 'Click the Weather tile on the Notch to expand into an atmospheric Bento view with temperature curves and weekly forecasts.',
      w4_b1: 'Smooth 8-hour temperature curve alongside easy-to-scan 7-day ranges',
      w4_b2: 'Track humidity, wind speed, UV index, pressure, and sunrise / sunset times',
      w4_b3: 'Atmospheric scenes shift naturally for sunny, cloudy, rainy, or clear nights',

      sc_eyebrow: 'SHORTCUTS & TRUST', sc_title: 'Effortless from the very first minute',
      sc_desc: 'Intuitive gestures and hotkeys that you can customize anytime inside Settings.',
      sc1_k: 'Hover / Click', sc1_v: 'Expand the Notch from its compact bar.',
      sc2_k: 'Double-click empty area', sc2_v: 'Pin or unpin the Notch open.',
      sc3_k: 'Left-drag', sc3_v: 'Move the Notch freely anywhere on screen.',
      sc4_v: 'Capture screen (hide Notch) — default hotkey.',
      sc5_v: 'Capture screen (include Notch) — default hotkey.',
      sc6_v: 'Quick-search options inside Settings.',

      tr1_t: 'Auto-hides for movies & games', tr1_d: 'Automatically steps aside during fullscreen videos, slides, and games.',
      tr2_t: 'Gentle on PCs & laptops', tr2_d: 'Starts instantly and runs quietly all day without draining battery.',
      tr3_t: 'Data stays on your PC', tr3_d: 'Tasks, notes, and preferences stay local with zero usage tracking.',
      tr4_t: 'Skips passwords automatically', tr4_d: 'Clipboard history automatically avoids saving sensitive passwords.',

      dl_eyebrow: 'FREE DOWNLOAD', dl_title: 'Get started in just seconds',
      dl_desc: 'Completely free for Windows 10 and Windows 11. No ads, no complicated installer, and built-in update checks inside Settings.',
      dl_recommended: 'Recommended', dl_x64_sub: 'Most popular · Intel / AMD',
      dl_x64_title: 'For most Windows PCs', dl_x64_note: 'Ideal for the vast majority of Windows 10/11 desktops and laptops. Download, extract, and open right away.',
      dl_btn_x64: 'Download for Windows (64-bit)',
      dl_arm_sub: 'Snapdragon / Surface ARM', dl_arm_badge: 'Battery friendly',
      dl_arm_title: 'For Windows ARM laptops', dl_arm_note: 'Tailored for thin-and-light laptops powered by Snapdragon X, Copilot+ PCs, and Surface Pro ARM.',
      dl_btn_arm64: 'Download for Windows ARM',
      qs_title: '3 simple steps to get started',
      qs1_t: 'Download & extract', qs1_d: 'Grab the version for your PC above and extract it into any folder.',
      qs2_t: 'Launch NotchNeik', qs2_d: 'Double-click the app — the Notch appears at the top of your screen immediately.',
      qs3_t: 'Make it yours', qs3_d: 'Pick your favorite glass style, mascot, and turn on start with Windows inside Settings.',
      dl_oss_note: 'NotchNeik is free and open-source software.', dl_oss_link: 'Learn more on GitHub →',
      footer_desc: 'A living, all-in-one Notch for Windows 10 & 11. Free and open source.',
      footer_built: 'Crafted for Windows 10 & 11 users'
    }
  };

  let lang = 'vi';
  const $ = (sel) => document.querySelector(sel);
  const $$ = (sel) => Array.from(document.querySelectorAll(sel));

  function hydrateVisuals() {
    $$('[data-ring-svg]').forEach((el) => {
      const pct = Number(el.getAttribute('data-ring-svg')) || 0;
      const color = el.getAttribute('data-color') || '#30D158';
      const size = Number(el.getAttribute('data-size')) || 16;
      const stroke = Number(el.getAttribute('data-stroke')) || 2.2;
      el.insertAdjacentHTML('afterbegin', ringSvg(pct, color, size, stroke));
    });

    $$('[data-icon]').forEach((el) => {
      const name = el.getAttribute('data-icon');
      const sz = Number(el.getAttribute('data-size')) || 14;
      el.innerHTML = iconSvg(name, sz);
    });

    $$('[data-mascot-svg]').forEach((el) => {
      const kind = el.getAttribute('data-mascot-svg');
      const w = Number(el.getAttribute('data-w')) || 150;
      const h = Number(el.getAttribute('data-h')) || 30;
      el.innerHTML = mascotFaceSvg(kind, w, h);
    });

    $$('[data-qr-svg]').forEach((el) => {
      el.innerHTML = MINI_QR_SVG;
    });
  }

  function applyI18n() {
    const dict = I18N[lang] || I18N.vi;
    document.documentElement.lang = lang;
    if (dict.page_title) document.title = dict.page_title;
    $$('[data-i18n]').forEach((el) => {
      const key = el.getAttribute('data-i18n');
      if (dict[key] !== undefined) el.textContent = dict[key];
    });
    $$('.lang-opt').forEach((opt) => opt.classList.toggle('active', opt.getAttribute('data-lang') === lang));
  }

  function bindNavAndLang() {
    $('#langToggle')?.addEventListener('click', () => {
      lang = lang === 'vi' ? 'en' : 'vi';
      applyI18n();
    });

    const menuBtn = $('#mobileMenuBtn');
    const mobileNav = $('#mobileNav');
    if (menuBtn && mobileNav) {
      menuBtn.addEventListener('click', () => {
        const hidden = mobileNav.hasAttribute('hidden');
        if (hidden) { mobileNav.removeAttribute('hidden'); menuBtn.setAttribute('aria-expanded', 'true'); }
        else { mobileNav.setAttribute('hidden', ''); menuBtn.setAttribute('aria-expanded', 'false'); }
      });
      mobileNav.querySelectorAll('a').forEach((a) => a.addEventListener('click', () => {
        mobileNav.setAttribute('hidden', '');
        menuBtn.setAttribute('aria-expanded', 'false');
      }));
    }
  }

  function syncLatestRelease() {
    if (typeof fetch !== 'function') return;
    fetch(REPO_API_LATEST, { headers: { Accept: 'application/vnd.github+json' } })
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (!data || !Array.isArray(data.assets)) return;
        const ver = (data.tag_name || '').replace(/^v/, '') || FALLBACK_VERSION;
        const x64 = data.assets.find((a) => /x64\.zip$/i.test(a.name));
        const arm64 = data.assets.find((a) => /arm64\.zip$/i.test(a.name));
        if ($('#heroVersionBadge')) $('#heroVersionBadge').textContent = `v${ver}`;
        const x64Url = x64 ? x64.browser_download_url : (data.html_url || REPO_RELEASES_LATEST);
        const armUrl = arm64 ? arm64.browser_download_url : (data.html_url || REPO_RELEASES_LATEST);
        ['#heroBtnX64', '#dlBtnX64'].forEach((s) => { if ($(s)) $(s).href = x64Url; });
        ['#heroBtnArm64', '#dlBtnArm64'].forEach((s) => { if ($(s)) $(s).href = armUrl; });
      })
      .catch(() => { /* Keep fallback v3.0.1 */ });
  }

  function layoutMusicHubCoverflow() {
    const stage = $('#mhCoverflow');
    if (!stage) return;
    const sw = stage.clientWidth || 960;
    const step1 = Math.min(168, Math.max(108, sw * 0.165));
    const step2 = Math.min(82, Math.max(46, sw * 0.076));
    stage.querySelectorAll('.mh-cf-card').forEach((el) => {
      const d = Number(el.getAttribute('data-cf-offset')) || 0;
      const abs = Math.abs(d);
      const sign = d < 0 ? -1 : (d > 0 ? 1 : 0);
      const tx = Math.round(sign * (abs <= 1 ? abs * step1 : step1 + (abs - 1) * step2));
      const isCur = el.classList.contains('is-current');
      const centerScale = isCur ? 1.0 : 0.96;
      const scale = abs < 1
        ? centerScale + (0.7 - centerScale) * abs
        : Math.max(0.46, 0.7 - (abs - 1) * 0.042);
      const ty = Math.min(14, Math.pow(abs, 1.15) * 6.5);
      const rotY = -sign * Math.min(52, Math.pow(abs, 0.82) * 28);
      el.style.transform = abs === 0
        ? 'none'
        : `perspective(820px) translate3d(${tx}px, ${ty.toFixed(1)}px, 0) rotateY(${rotY.toFixed(1)}deg) scale(${scale.toFixed(3)})`;
      el.style.zIndex = String(200 - Math.round(abs * 20));
      el.style.opacity = abs > 5 ? '0' : '1';
      const dim = el.querySelector('.cf-dim');
      if (dim) dim.style.opacity = abs === 0 ? '0' : Math.min(0.56, 0.14 + abs * 0.095).toFixed(2);
    });
  }

  function setMusicHubTheme(theme) {
    const win = $('#mhWindow');
    if (!win) return;
    const next = theme === 'light' ? 'light' : 'dark';
    win.setAttribute('data-mh-theme', next);
    const ico = $('#mhThemeIco');
    if (ico) ico.innerHTML = iconSvg(next === 'dark' ? 'Sun' : 'Moon', 14);
    $$('[data-mh-set-theme]').forEach((btn) => {
      btn.classList.toggle('active', btn.getAttribute('data-mh-set-theme') === next);
    });
  }

  function bindMusicHubTheme() {
    $('#mhThemeBtn')?.addEventListener('click', () => {
      const cur = $('#mhWindow')?.getAttribute('data-mh-theme') === 'light' ? 'light' : 'dark';
      setMusicHubTheme(cur === 'dark' ? 'light' : 'dark');
    });
    $$('[data-mh-set-theme]').forEach((btn) => {
      btn.addEventListener('click', () => setMusicHubTheme(btn.getAttribute('data-mh-set-theme')));
    });
    let resizeTimer;
    window.addEventListener('resize', () => {
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(layoutMusicHubCoverflow, 100);
    });
  }

  hydrateVisuals();
  bindNavAndLang();
  bindMusicHubTheme();
  applyI18n();
  setMusicHubTheme('dark');
  layoutMusicHubCoverflow();
  syncLatestRelease();
})();
