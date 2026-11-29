// The chrome's icons, as SVG markup (put in with innerHTML: markup, not
// styles, so the release CSP lets it in). They draw in currentColor.

/** A 16 px icon with Settings' rounded strokes. */
const svg = (body: string) =>
  `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

/** A gear: Settings, and its General tab. */
export const GEAR = svg(
  `<circle cx="8" cy="8" r="2.2"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.15 1.15M11.45 11.45l1.15 1.15M3.4 12.6l1.15-1.15M11.45 4.55l1.15-1.15"/><circle cx="8" cy="8" r="4.6"/>`,
);

/** Settings' tabs. */
export const SETTINGS_ICONS = {
  appearance: svg(`<circle cx="8" cy="8" r="5.75"/><path d="M8 2.25a5.75 5.75 0 0 1 0 11.5z" fill="currentColor" stroke="none"/>`),
  shortcuts: svg(`<rect x="1.5" y="4" width="13" height="8.5" rx="1.75"/><path d="M4 6.75h.01M6.67 6.75h.01M9.33 6.75h.01M12 6.75h.01M5 9.75h6"/>`),
  about: svg(`<circle cx="8" cy="8" r="6"/><path d="M8 7.25v4M8 4.9h.01"/>`),
  updates: svg(`<path d="M13.5 8a5.5 5.5 0 0 1-9.6 3.65M2.5 8a5.5 5.5 0 0 1 9.6-3.65"/><path d="M12.4 1.9v2.6H9.8M3.6 14.1v-2.6h2.6"/>`),
};

/** An ×: close. */
export const CLOSE = svg(`<path d="M4 4l8 8M12 4l-8 8"/>`);

/** The sidebar: a window with its left column marked. */
export const SIDEBAR = `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3">
<rect x="1.5" y="2.5" width="13" height="11" rx="2.5"/><line x1="5.5" y1="2.5" x2="5.5" y2="13.5"/></svg>`;

/** Theme: a circle, half dark. */
export const THEME = `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3">
<circle cx="8" cy="8" r="5.75"/><path d="M8 2.25a5.75 5.75 0 0 1 0 11.5z" fill="currentColor" stroke="none"/></svg>`;

/** Shortcuts: a keyboard. */
export const KEYS = `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3">
<rect x="1.5" y="4" width="13" height="8.5" rx="1.75"/>
<path d="M4 6.75h.01M6.67 6.75h.01M9.33 6.75h.01M12 6.75h.01M5 9.75h6" stroke-linecap="round" stroke-width="1.4"/></svg>`;

/** Update: an arrow up. */
export const UPDATE = `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
<path d="M8 13V3.5M3.75 7.5L8 3.25l4.25 4.25"/></svg>`;
