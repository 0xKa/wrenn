//! Sharp-origami 24×24 SVG UI icons and the isometric paper wren mark.
//!
//! Geometry comes directly from the decided icon set (`docs/design.md`): `1.75 px` square-cap,
//! miter-join strokes for utility icons, and solid filled glyphs for transport controls.

use rune::Icon;

/// Isometric white paper wren app mark (multi-color SVG, 128×128 viewBox).
pub static WREN: Icon = Icon::svg(
    "wrenn-mark",
    r##"<svg viewBox="0 0 128 128">
  <g stroke="#000" stroke-opacity="0.08" stroke-width="1" stroke-linejoin="round">
    <polygon points="24.19,64 55.35,46 24.19,28" fill="#FAF8F3"/>
    <polygon points="24.19,28 55.35,10 55.35,46" fill="#DAD4C8"/>
    <polygon points="55.35,82 55.35,46 86.5,64" fill="#FFFFFF"/>
    <polygon points="55.35,82 86.5,64 86.5,100" fill="#FAF8F3"/>
    <polygon points="55.35,82 86.5,100 55.35,118" fill="#DAD4C8"/>
    <polygon points="55.35,82 55.35,118 24.19,100" fill="#C4BDB0"/>
    <polygon points="55.35,82 24.19,100 24.19,64" fill="#DAD4C8"/>
    <polygon points="55.35,82 24.19,64 55.35,46" fill="#ECE7DE"/>
    <polygon points="55.35,46 86.5,64 86.5,28" fill="#FFFFFF"/>
    <polygon points="86.5,37.69 103.81,46 86.5,54.31" fill="#EE9A4D" stroke="none"/>
    <circle cx="76.12" cy="43.23" r="4.15" fill="#2E2A26" stroke="none"/>
  </g>
</svg>"##,
);

/// The wren looking to the left, cut close so that it stands on the lower right corner of its box.
pub static WREN_PERCHED: Icon = Icon::svg(
    "wrenn-perched",
    r##"<svg viewBox="-6.3 8.3 110.2 110.2">
  <g stroke="#000" stroke-opacity="0.08" stroke-width="1" stroke-linejoin="round">
    <polygon points="103.81,64 72.65,46 103.81,28" fill="#FAF8F3"/>
    <polygon points="103.81,28 72.65,10 72.65,46" fill="#DAD4C8"/>
    <polygon points="72.65,82 72.65,46 41.5,64" fill="#FFFFFF"/>
    <polygon points="72.65,82 41.5,64 41.5,100" fill="#FAF8F3"/>
    <polygon points="72.65,82 41.5,100 72.65,118" fill="#DAD4C8"/>
    <polygon points="72.65,82 72.65,118 103.81,100" fill="#C4BDB0"/>
    <polygon points="72.65,82 103.81,100 103.81,64" fill="#DAD4C8"/>
    <polygon points="72.65,82 103.81,64 72.65,46" fill="#ECE7DE"/>
    <polygon points="72.65,46 41.5,64 41.5,28" fill="#FFFFFF"/>
    <polygon points="41.5,37.69 24.19,46 41.5,54.31" fill="#EE9A4D" stroke="none"/>
    <circle cx="51.88" cy="43.23" r="4.15" fill="#2E2A26" stroke="none"/>
  </g>
</svg>"##,
);

/// [`WREN_PERCHED`] in more shade. White paper is hard to see on the light desk.
pub static WREN_PERCHED_LIGHT: Icon = Icon::svg(
    "wrenn-perched-light",
    r##"<svg viewBox="-6.3 8.3 110.2 110.2">
  <g stroke="#000" stroke-opacity="0.16" stroke-width="1" stroke-linejoin="round">
    <polygon points="103.81,64 72.65,46 103.81,28" fill="#C8C6C2"/>
    <polygon points="103.81,28 72.65,10 72.65,46" fill="#AEAAA0"/>
    <polygon points="72.65,82 72.65,46 41.5,64" fill="#CCCCCC"/>
    <polygon points="72.65,82 41.5,64 41.5,100" fill="#C8C6C2"/>
    <polygon points="72.65,82 41.5,100 72.65,118" fill="#AEAAA0"/>
    <polygon points="72.65,82 72.65,118 103.81,100" fill="#9D978D"/>
    <polygon points="72.65,82 103.81,100 103.81,64" fill="#AEAAA0"/>
    <polygon points="72.65,82 103.81,64 72.65,46" fill="#BDB9B2"/>
    <polygon points="72.65,46 41.5,64 41.5,28" fill="#CCCCCC"/>
    <polygon points="41.5,37.69 24.19,46 41.5,54.31" fill="#EE9A4D" stroke="none"/>
    <circle cx="51.88" cy="43.23" r="4.15" fill="#2E2A26" stroke="none"/>
  </g>
</svg>"##,
);

pub static PLAY: Icon = Icon {
    name: "play",
    view: 24.0,
    body: r#"<polygon points="7,4.5 20,12 7,19.5" fill="currentColor"/>"#,
};

pub static PREV: Icon = Icon {
    name: "prev",
    view: 24.0,
    body: r#"<rect x="5" y="5" width="2.4" height="14" fill="currentColor"/><polygon points="19,5 9.2,12 19,19" fill="currentColor"/>"#,
};

pub static NEXT: Icon = Icon {
    name: "next",
    view: 24.0,
    body: r#"<polygon points="5,5 14.8,12 5,19" fill="currentColor"/><rect x="16.6" y="5" width="2.4" height="14" fill="currentColor"/>"#,
};

pub static SHUFFLE: Icon = Icon {
    name: "shuffle",
    view: 24.0,
    body: r#"<path d="M3 7h4.5l9 10H21M3 17h4.5l2.7-3M13.8 10l2.7-3H21M18 4l3 3-3 3M18 14l3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static REPEAT: Icon = Icon {
    name: "repeat",
    view: 24.0,
    body: r#"<path d="M4 11V7h16M17 4l3 3-3 3M20 13v4H4M7 20l-3-3 3-3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static REPEAT_ONE: Icon = Icon {
    name: "repeat-one",
    view: 24.0,
    body: r#"<path d="M4 11V7h16M17 4l3 3-3 3M20 13v4H4M7 20l-3-3 3-3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M12.3 9.5v5M11 10.6l1.3-1.1" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static VOLUME: Icon = Icon {
    name: "volume",
    view: 24.0,
    body: r#"<polygon points="3.5,9 8,9 13,4.5 13,19.5 8,15 3.5,15" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M16.2 9.2 18.2 12l-2 2.8M18.8 6.5 21.5 12l-2.7 5.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static MUTE: Icon = Icon {
    name: "mute",
    view: 24.0,
    body: r#"<polygon points="3.5,9 8,9 13,4.5 13,19.5 8,15 3.5,15" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M16.5 9.5 21 14M21 9.5 16.5 14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

#[allow(dead_code)] // Reserved for narrow/small responsive layouts (docs/design.md).
pub static QUEUE: Icon = Icon {
    name: "queue",
    view: 24.0,
    body: r#"<path d="M3.5 6.5h13M3.5 12h13M3.5 17.5h8.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><polygon points="16.5,14.2 21.5,17.2 16.5,20.2" fill="currentColor"/>"#,
};

pub static SEARCH: Icon = Icon {
    name: "search",
    view: 24.0,
    body: r#"<circle cx="10.5" cy="10.5" r="6.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M15.2 15.2 20.5 20.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static DISC: Icon = Icon {
    name: "disc",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><circle cx="12" cy="12" r="2.3" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static FOLDER: Icon = Icon {
    name: "folder",
    view: 24.0,
    body: r#"<polygon points="3.5,5.5 9.5,5.5 11.5,8 20.5,8 20.5,18.5 3.5,18.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static SETTINGS: Icon = Icon {
    name: "settings",
    view: 24.0,
    body: r#"<polygon points="10.24,5.64 10.41,2.74 13.59,2.74 13.76,5.64 15.25,6.26 17.43,4.32 19.68,6.57 17.74,8.75 18.36,10.24 21.26,10.41 21.26,13.59 18.36,13.76 17.74,15.25 19.68,17.43 17.43,19.68 15.25,17.74 13.76,18.36 13.59,21.26 10.41,21.26 10.24,18.36 8.75,17.74 6.57,19.68 4.32,17.43 6.26,15.25 5.64,13.76 2.74,13.59 2.74,10.41 5.64,10.24 6.26,8.75 4.32,6.57 6.57,4.32 8.75,6.26" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><polygon points="14.77,13.15 13.15,14.77 10.85,14.77 9.23,13.15 9.23,10.85 10.85,9.23 13.15,9.23 14.77,10.85" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static PLAYLIST: Icon = Icon {
    name: "playlist",
    view: 24.0,
    body: r#"<path d="M3.5 6.5h11M3.5 11.5h11M3.5 16.5h7M18 6v10" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><rect x="14.2" y="14.5" width="3.8" height="3.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M18 6l3 1.4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static CHEV_LEFT: Icon = Icon {
    name: "chev-left",
    view: 24.0,
    body: r#"<polyline points="15,5.5 8.5,12 15,18.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static CHEV_RIGHT: Icon = Icon {
    name: "chev-right",
    view: 24.0,
    body: r#"<polyline points="9,5.5 15.5,12 9,18.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

#[allow(dead_code)] // Reserved for narrow/small responsive layouts (docs/design.md).
pub static MORE: Icon = Icon {
    name: "more",
    view: 24.0,
    body: r#"<rect x="4.5" y="10.6" width="2.8" height="2.8" fill="currentColor"/><rect x="10.6" y="10.6" width="2.8" height="2.8" fill="currentColor"/><rect x="16.7" y="10.6" width="2.8" height="2.8" fill="currentColor"/>"#,
};

pub static CLOSE: Icon = Icon {
    name: "close",
    view: 24.0,
    body: r#"<path d="M6.5 6.5 17.5 17.5M17.5 6.5 6.5 17.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static FAN: Icon = Icon {
    name: "fan",
    view: 24.0,
    body: r#"<polygon points="8,6.5 16,6.5 16,17.5 8,17.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M4.8 8.2 2.8 8.7 5 17l.8-.2M19.2 8.2l2 .5L19 17l-.8-.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static FULL_SCREEN: Icon = Icon {
    name: "full-screen",
    view: 24.0,
    body: r#"<path d="M4.5 9V4.5H9M15 4.5h4.5V9M19.5 15v4.5H15M9 19.5H4.5V15" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static LEAVE_FULL_SCREEN: Icon = Icon {
    name: "leave-full-screen",
    view: 24.0,
    body: r#"<path d="M9 4.5V9H4.5M19.5 9H15V4.5M15 19.5V15h4.5M4.5 15H9v4.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static PLUS: Icon = Icon {
    name: "plus",
    view: 24.0,
    body: r#"<path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static IMPORT: Icon = Icon {
    name: "import",
    view: 24.0,
    body: r#"<path d="M12 4.5v10.5M8 11l4 4 4-4M4.5 15.5v4h15v-4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static EXPORT: Icon = Icon {
    name: "export",
    view: 24.0,
    body: r#"<path d="M12 15V4.5M8 8.5l4-4 4 4M4.5 15.5v4h15v-4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static EDIT: Icon = Icon {
    name: "edit",
    view: 24.0,
    body: r#"<polygon points="4.5,19.5 6,14.5 15.8,4.7 19.3,8.2 9.5,18" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static TRASH: Icon = Icon {
    name: "trash",
    view: 24.0,
    body: r#"<path d="M4.5 6.5h15M9 6.5V4.5h6v2M6.5 6.5l1 13h9l1-13M10 10.5v5.5M14 10.5v5.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static CHECK: Icon = Icon {
    name: "check",
    view: 24.0,
    body: r#"<polyline points="5,12.5 10,17.5 19.5,7" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static CONTRAST: Icon = Icon {
    name: "contrast",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M12 3.8a8.2 8.2 0 0 1 0 16.4z" fill="currentColor"/>"#,
};

pub static PLAY_OUTLINE: Icon = Icon {
    name: "play-outline",
    view: 24.0,
    body: r#"<polygon points="7.5,5 18.5,12 7.5,19" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static BIG_VIEW: Icon = Icon {
    name: "big-view",
    view: 24.0,
    body: r#"<path d="M4 8V4H8M16 4h4V8M20 16v4H16M8 20H4V16" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><rect x="8.5" y="8.5" width="7" height="7" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static PICTURE: Icon = Icon {
    name: "picture",
    view: 24.0,
    body: r#"<rect x="4" y="4" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M4 17 9.5 11.5 14 16 16.5 13.5 20 17" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><rect x="14" y="7" width="2.6" height="2.6" fill="currentColor"/>"#,
};

pub static INFO: Icon = Icon {
    name: "info",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M12 11.5v4.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><rect x="10.9" y="7" width="2.2" height="2.2" fill="currentColor"/>"#,
};

pub static TAG: Icon = Icon {
    name: "tag",
    view: 24.0,
    body: r#"<polygon points="4,4 12.5,4 20.5,12 12,20.5 4,12.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><rect x="7.3" y="7.3" width="2.4" height="2.4" fill="currentColor"/>"#,
};

pub static SPARKLE: Icon = Icon {
    name: "sparkle",
    view: 24.0,
    body: r#"<polygon points="12,3.5 14.2,9.8 20.5,12 14.2,14.2 12,20.5 9.8,14.2 3.5,12 9.8,9.8" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static CODE: Icon = Icon {
    name: "code",
    view: 24.0,
    body: r#"<path d="M8 6.5 2.8 12 8 17.5M16 6.5 21.2 12 16 17.5M13.5 4.8 10.5 19.2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static BUG: Icon = Icon {
    name: "bug",
    view: 24.0,
    body: r#"<polygon points="9,8 15,8 17,11 17,16 14,19.5 10,19.5 7,16 7,11" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M9 8 7.5 4.8M15 8 16.5 4.8M7 13H3.5M17 13h3.5M7.5 16.8 4.5 19M16.5 16.8 19.5 19M12 12v7" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static HEART: Icon = Icon {
    name: "heart",
    view: 24.0,
    body: r#"<polygon points="12,19.8 3.6,11.4 3.6,7.6 6.6,4.8 9.4,4.8 12,7.4 14.6,4.8 17.4,4.8 20.4,7.6 20.4,11.4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static COPY: Icon = Icon {
    name: "copy",
    view: 24.0,
    body: r#"<rect x="8.5" y="8.5" width="11" height="11" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/><path d="M5.5 15.5h-1v-11h11v1" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};

pub static OPEN: Icon = Icon {
    name: "open",
    view: 24.0,
    body: r#"<path d="M10 5H4.5V19.5H19V14M14 4.5h5.5V10M19 5 11 13" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="square" stroke-linejoin="miter"/>"#,
};
