import { equal, ok } from "node:assert/strict";
import { readFileSync } from "node:fs";
import { beforeEach, test } from "node:test";

process.env.TZ = "America/New_York";
const { serverDay, serverHour, withYourTime, yourTime } = await import("./server-time.ts");

const WINTER = new Date("2026-12-30T16:20:00Z");
const SUMMER = new Date("2026-07-30T16:20:00Z");
const on = (zone: string | undefined) => void ((globalThis as any).__lootnapZone = zone);
const yours = (hour: number, now: Date, hours = "h12") => yourTime(hour, now, `en-u-hc-${hours}`)?.replace(/\s/g, " ");
beforeEach(() => on("Etc/UTC"));

test("an hour of the server's is another one for the user, by the season", () => {
    equal(yours(18, WINTER), "1:00 PM");
    equal(yours(18, SUMMER), "2:00 PM");
    equal(yours(3, WINTER, "h23"), "22:00");
    on("Asia/Kolkata");
    equal(yours(18, WINTER), "7:30 AM");
});

test("the change of the clocks counts from the day it is", () => {
    // New York changes at 07:00 UTC on Mar 14 2027: the next 18:00 is after that.
    equal(yours(18, new Date("2027-03-13T20:00:00Z")), "2:00 PM");
    equal(yours(18, new Date("2027-03-13T17:00:00Z")), "1:00 PM");
    // Berlin has no 02:00 that night.
    on("Europe/Berlin");
    ok(yours(2, new Date("2027-03-27T20:00:00Z")));
});

test("nothing is said where the time is the same, and on a computer without a server", () => {
    for (const zone of ["America/New_York", "America/Toronto", undefined]) {
        on(zone);
        equal(yours(18, WINTER), undefined);
        equal(withYourTime("Next check at 18:00", WINTER, "en"), "Next check at 18:00");
    }
});

test("the day and the hour of a check are the server's", () => {
    const late = new Date("2026-12-31T02:00:00Z");
    equal(serverHour(late), 2);
    ok(serverDay(late) !== serverDay(WINTER));
    on(undefined);
    equal(serverHour(late), 21);
    equal(serverDay(late), serverDay(WINTER));
    equal(serverHour(new Date("2026-12-31T05:00:00Z")), 0);
});

test("a zone that nobody knows is UTC, as for the server's system", () => {
    for (const zone of ["", "Europe/Berln"]) {
        on(zone);
        equal(yours(18, WINTER), "1:00 PM");
    }
});

test("the line of the menu gets the user's time", () => {
    const line = withYourTime("Next check at 18:00", WINTER, "en-u-hc-h12").replace(/\s/g, " ");
    equal(line, "Next check at 6:00 PM server's time, 1:00 PM yours");
    for (const other of ["Next check in about 5 hours", "Next check within the hour"]) equal(withYourTime(other, WINTER, "en"), other);
    ok(readFileSync(new URL("../src/schedule.rs", import.meta.url), "utf8").includes('format!("Next check at {hour}:00")'), "the line as Rust writes it");
});
