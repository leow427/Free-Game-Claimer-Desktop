// A page and its server, without a browser. `cargo test` runs this too (src/web.rs).
import { deepEqual, equal, ok } from "node:assert/strict";
import { beforeEach, mock, test } from "node:test";

class Stream {
    static all: Stream[] = [];
    onmessage = (_: { data: string }): void => undefined;
    onerror = (): void => undefined;
    isOpen = true;
    constructor() {
        Stream.all.push(this);
    }
    close() {
        this.isOpen = false;
    }
    say = (...words: unknown[]) => this.onmessage({ data: JSON.stringify(words) });
}

let told: boolean[];
let woken: number;
let asked: RequestInit[];
let answer: () => Promise<object>;
let page: { hidden: boolean; look: () => void };
const stream = () => Stream.all.at(-1)!;
const open = () => Stream.all.filter(({ isOpen }) => isOpen).length;

/** Seconds in which the server says that it is there, or nothing. */
async function pass(seconds: number, isServerThere: boolean) {
    for (let second = 0; second < seconds; second++) {
        if (isServerThere) stream().say("pulse");
        mock.timers.tick(1_000);
        // What a request's answer leads to.
        for (let step = 0; step < 5; step++) await Promise.resolve();
    }
}

beforeEach(async () => {
    mock.timers.reset();
    mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 1_800_000_000_000 });
    [Stream.all, told, asked, woken] = [[], [], [], 0];
    answer = () => new Promise(() => undefined);
    page = { hidden: false, look: () => undefined };
    const document = { get hidden() { return page.hidden; }, addEventListener: (_: string, listener: () => void) => (page.look = listener) };
    Object.assign(globalThis, {
        __lootnapPage: "7f", __lootnap: {}, EventSource: Stream, document,
        fetch: (_: string, init: RequestInit) => (asked.push(init), answer()),
    });
    // A page of its own for each test.
    const { follow } = await import(`./web-live.ts?${Math.random()}`);
    follow((isConnected: boolean) => told.push(isConnected), () => woken++);
    stream().say("hello", "a");
});

test("a server that says something every second is there", async () => {
    await pass(120, true);
    deepEqual([told, Stream.all.length, woken], [[true], 1, 0]);
});

test("one that hangs is away, and the page comes back to it by itself", async () => {
    await pass(18, false);
    deepEqual(told, [true]);
    await pass(3, false);
    deepEqual([told, open()], [[true, false], 0]);
    await pass(3, false);
    ok(asked[0].signal, "a request that hangs has to end");
    answer = async () => ({ ok: true, type: "basic", status: 200 });
    await pass(1, false);
    equal(open(), 0, "the first request still hangs");
});

test("after a request that failed it asks again", async () => {
    answer = async () => Promise.reject(new Error("no answer in time"));
    await pass(26, false);
    ok(asked.length >= 2);
    answer = async () => ({ ok: true, type: "basic", status: 200 });
    await pass(3, false);
    equal(open(), 1);
    stream().say("hello", "a");
    deepEqual(told, [true, false, true]);
});

test("a page that can be seen again says within three seconds that nobody answers", async () => {
    page.hidden = true;
    page.look();
    equal(open(), 0);
    mock.timers.tick(3_600_000);
    page.hidden = false;
    page.look();
    await pass(1, false);
    deepEqual(told, [true]);
    await pass(2, false);
    deepEqual(told, [true, false]);
    // A slow one is still welcome.
    stream().say("hello", "a");
    deepEqual([told, open(), asked.length], [[true, false, true], 1, 0]);
});

test("so does one on a computer that slept, whose connection looks open", async () => {
    await pass(5, true);
    // No timer runs in its sleep, and then each once.
    mock.timers.setTime(Date.now() + 3_600_000);
    const before = stream();
    await pass(1, false);
    deepEqual([before.isOpen, open(), told], [false, 1, [true]]);
    equal(woken, 1, "the user is back at a page that was in front all along");
    await pass(3, false);
    deepEqual(told, [true, false]);
});

test("waking is coming back also where the connection was lost before the sleep, but not to a page nobody sees", async () => {
    answer = async () => ({ ok: true, type: "basic", status: 200 });
    await pass(1, true);
    stream().onerror();
    mock.timers.setTime(Date.now() + 3_600_000);
    await pass(3, false);
    stream().say("hello", "a");
    deepEqual([open(), told, woken], [1, [true, false, true], 1]);
    page.hidden = true;
    page.look();
    // A browser lets the timers of a hidden page run once a minute.
    mock.timers.setTime(Date.now() + 60_000);
    await pass(1, false);
    equal(woken, 1);
});
