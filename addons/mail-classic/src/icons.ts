/** Folder icons: 24×24 outline paths, drawn with a 1.8 stroke and round joins. */
export const ICONS = {
  inbox: "M3 13l3-8h12l3 8v6H3z M3 13h5l1.5 2.5h5L16 13h5",
  archive: "M3 4h18v4H3z M5 8v12h14V8 M10 12h4",
  send: "M21 3L3 10.5l7 2.5 2.5 7z M10 13l11-10",
  pencil: "M4 20l1-4L16 5l3 3L8 19z M14 7l3 3",
  trash: "M4 6h16 M9 6V3.5h6V6 M6 6l1 14h10l1-14",
  ban: "M12 3a9 9 0 1 0 0.01 0z M5.6 5.6l12.8 12.8",
  folder: "M3 6h6l2 2h10v11H3z",
  star: "M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z",
  tag: "M3 3h8l10 10-8 8L3 11z M7.5 7.5h.01",
  briefcase: "M3 8h18v11H3z M9 8V5h6v3 M3 13h18",
  home: "M3 11l9-7 9 7 M5 9.5V20h14V9.5 M10 20v-6h4v6",
  receipt: "M6 3h12v18l-3-2-3 2-3-2-3 2z M9 8h6 M9 12h6",
  heart: "M12 20s-8-5-8-10.5A4.5 4.5 0 0 1 12 7a4.5 4.5 0 0 1 8 2.5C20 15 12 20 12 20z",
  bell: "M6 16V11a6 6 0 0 1 12 0v5l2 2H4z M10 20.5h4",
  plane: "M2 13l20-8-6 15-3-6z M13 14l9-9",
  people: "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 1 0 0 7z M2.5 20a6.5 6.5 0 0 1 13 0 M16 4.5a3.5 3.5 0 0 1 0 6.5 M18 14.5a6.5 6.5 0 0 1 3.5 5.5",
} as const;

export type IconName = keyof typeof ICONS;

export const ICON_NAMES = Object.keys(ICONS) as IconName[];
