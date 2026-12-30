// "Every day at" is an hour of the clock where Lootnap claims. On a server's page that need not be the clock of whoever reads it.

/** The server's time zone. From Rust, like the page's first values (src/web.rs). Undefined on a computer without a server. */
const zone = (): string | undefined => (globalThis as { __lootnapZone?: string }).__lootnapZone;

const clocks = new Map<string | undefined, Intl.DateTimeFormat>();

function clock(timeZone: string | undefined): Intl.DateTimeFormat {
    let known = clocks.get(timeZone);
    if (!known) {
        const parts = { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23" } as const;
        try {
            known = new Intl.DateTimeFormat("en-US", { ...parts, timeZone });
        } catch {
            // shortcut: Linux takes a mistyped zone for UTC too, but it knows "CET-1CEST", read that once somebody sets such a TZ.
            known = clock("UTC");
        }
        clocks.set(timeZone, known);
    }
    return known;
}

/** Such as "12/30/2026" and "18:05". */
const onServer = (date: Date): string[] => clock(zone()).format(date).split(", ");

// For upstream's rule of when a check is due (scripts/bundle.mjs).
export const serverDay = (date: Date): string => onServer(date)[0];
export const serverHour = (date: Date): number => Number(onServer(date)[1].slice(0, 2));

const MINUTE_MS = 60_000;
const HOURS_TO_LOOK_AT = 48;

/** When it is `hour` on the server next. By the hour, since a change of the clocks moves it and can leave one out. */
function nextAt(hour: number, now: Date): Date {
    const minute = Number(onServer(now)[1].slice(3));
    const at = new Date((Math.floor(now.getTime() / MINUTE_MS) + 60 - minute) * MINUTE_MS);
    for (let looked = 0; looked < HOURS_TO_LOOK_AT && serverHour(at) !== hour; looked++) at.setTime(at.getTime() + 60 * MINUTE_MS);
    return at;
}

/** As upstream's FrequencySelect shows them. */
const FORMAT = { hour: "numeric", minute: "2-digit" } as const;
export const hourLabel = (hour: number, locale: string): string => new Date(2000, 0, 1, hour).toLocaleTimeString(locale, FORMAT);

/** What the reader's clock shows when it is `hour` on the server. Undefined if it shows the same. */
export function yourTime(hour: number, now: Date, locale: string): string | undefined {
    const at = nextAt(hour, now);
    return clock(zone()).format(at) === clock(undefined).format(at) ? undefined : at.toLocaleTimeString(locale, FORMAT);
}

/** For the line that Rust writes in the menu (src/schedule.rs). */
export function withYourTime(line: string, now: Date, locale: string): string {
    const hour = Number(line.match(/^Next check at (\d+):00$/)?.[1] ?? NaN);
    const yours = Number.isNaN(hour) ? undefined : yourTime(hour, now, locale);
    return yours ? `Next check at ${hourLabel(hour, locale)} server's time, ${yours} yours` : line;
}
