// The games and the moments the cases are made of.

import { createHash } from "node:crypto";

export const HOUR = 60 * 60_000;

export const hash = (text) => createHash("sha256").update(text).digest("hex").slice(0, 32);
const slugOf = (title) => title.toLowerCase().replaceAll(" ", "-");

export const epicGame = (title, more = {}) => ({ title, slug: slugOf(title), id: hash(title), namespace: hash(`of ${title}`), ...more });
export const fabAsset = (title, more = {}) => ({
    title, slug: slugOf(title), id: hash(title), uid: hash(`Fab's ${title}`).replace(/(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-"), ...more,
});
export const freebie = (title, more = {}) => ({
    title, slug: slugOf(title), uuid: hash(title).replace(/(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-"), ...more,
});

const checked = (hoursAgo) => ({
    "local:claimFrequency": "every_6_hours",
    "local:lastOpened": new Date(Date.now() - hoursAgo * HOUR).toISOString(),
    "lootnap:alarms": [{ name: "checkFreeGames", scheduledTime: Date.now() + (6 - hoursAgo) * HOUR, periodInMinutes: 360 }],
});

/** As the tray finds it when a scheduled run is due. */
export const due = () => checked(7);
/** When the last run was an hour ago, so that the app starts none by itself. */
export const rested = () => checked(1);
