// The games and the moments the cases are made of.

import { createHash } from "node:crypto";

export const HOUR = 60 * 60_000;

export const hash = (text) => createHash("sha256").update(text).digest("hex").slice(0, 32);
const slugOf = (title) => title.toLowerCase().replaceAll(" ", "-");

export const epicGame = (title, more = {}) => ({ title, slug: slugOf(title), id: hash(title), namespace: hash(`of ${title}`), ...more });
export const freebie = (title) => ({ title, slug: slugOf(title), uuid: hash(title).replace(/(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-") });

/** As the tray finds it when a scheduled run is due. */
export const due = () => ({
    "local:claimFrequency": "every_6_hours",
    "local:lastOpened": new Date(Date.now() - 7 * HOUR).toISOString(),
    "fgcd:alarms": [{ name: "checkFreeGames", scheduledTime: Date.now() - 60_000, periodInMinutes: 360 }],
});
