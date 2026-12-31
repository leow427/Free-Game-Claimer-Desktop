// Lootnap in the container, where its window is a web page behind a login (docs/container.md): whether a person who has only their browser
// can sign in, solve a captcha, claim and see how Lootnap is doing. Their clicks go through the page to the store's window.

import { deepEqual, equal, ok } from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { Visitor } from "../browser.mjs";
import { HOUR, due, epicGame, rested } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

const RUN_MS = 3 * 60_000;
/** The first byte of that message in VNC's protocol. */
const SET_DESKTOP_SIZE = 251;
const PHONE = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true };

/** As a run leaves it in storage. */
const listed = (title) => ({ title, platform: "Epic Games", link: `https://store.epicgames.com/en-US/p/${epicGame(title).slug}`, img: "" });

/** One after another: the page shows the container's one screen, with every window on it. */
const onPage = (name, kind, play) => ({
    name: `the page: ${name}`,
    isElsewhere: !process.env.LOOTNAP_CONTAINER,
    isAlone: true,
    async play({ store, app }) {
        const { storage, pending, ...visitorKind } = kind;
        if (pending) writeFileSync(join(app.dir, "pending.json"), JSON.stringify({ games: pending, missed: {} }));
        app.start([], storage ?? rested());
        const visitor = await Visitor.arrive(app, visitorKind);
        try {
            await play({ store, app, user: app.user, visitor });
            deepEqual(visitor.complaints, []);
        } catch (error) {
            // Without one the error still counts.
            await visitor.picture(`failed at ${name}`).catch(() => {});
            throw error;
        } finally {
            await visitor.leave();
        }
    },
});

export const cases = [
    onPage("sign in to a store, then claim", { storage: { ...rested(), "local:epicLoggedIn": false } }, async ({ store, app, user, visitor }) => {
        store.games = [epicGame("Lantern Keeper")];
        store.signedIn.delete("epic");
        await visitor.picture("the login");
        await visitor.signIn("not the password");
        await visitor.reads("That name and password don't match.");
        await visitor.signIn();
        await visitor.reads("Sign in to Epic Games");
        await visitor.picture("signed out");

        await visitor.page.locator("li", { hasText: "Epic Games" }).getByRole("button", { name: "Sign in" }).click();
        await visitor.panel();
        await visitor.reads('Sign in to Epic Games with your email and password, and tick "Remember me" if you see it: with Google, Epic signs you out after 8 hours');
        await visitor.reads("www.epicgames.com");
        const window = await user.window("Sign in to Epic Games");
        await user.reads(window, "Password");
        await visitor.picture("a sign-in");
        // A person too waits for the cursor and for their own words: a click can overtake keys that the window has yet to take.
        await visitor.clickOn(user, window, "Email Address");
        await user.holds(window, "Email Address", "");
        await visitor.page.keyboard.type(ACCOUNT.email, { delay: 20 });
        await user.holds(window, "Email Address", ACCOUNT.email);
        await visitor.clickOn(user, window, "Password");
        await user.holds(window, "Password", "");
        // As a password manager's user does it.
        await visitor.context.grantPermissions(["clipboard-read", "clipboard-write"]);
        await visitor.page.evaluate((text) => navigator.clipboard.writeText(text), ACCOUNT.password);
        await visitor.button("Paste").click();
        await user.holds(window, "Password", ACCOUNT.password);
        await visitor.clickOn(user, window, "Continue");
        await visitor.panel(false, 60_000);
        await visitor.page.locator("li", { hasText: "Epic Games" }).getByText("Signed in", { exact: true }).first().waitFor();
        // The other store that is on from the start.
        await visitor.reads("Sign in to IndieGala");
        equal(app.stored()["local:epicLoggedIn"], true);

        await visitor.button("Claim now").click();
        await visitor.reads("Checking the stores…");
        equal(await visitor.page.locator(".web-panel.is-open").count(), 0, "a claim that needs nobody shows its window");
        await visitor.reads("Last check, less than an hour ago: claimed: Lantern Keeper", RUN_MS);
        deepEqual(store.orders, ["lantern-keeper"]);
        await visitor.button("Claimed").click();
        await visitor.reads("Lantern Keeper");
        const [list] = await Promise.all([visitor.page.waitForEvent("download"), visitor.page.locator(".claimed-footer button").click()]);
        ok(readFileSync(await list.path(), "utf8").includes("Lantern Keeper"));
        await visitor.picture("claimed");
    }),
    onPage("a captcha", {}, async ({ store, user, visitor }) => {
        store.games = [epicGame("Amber Tide", { captchaMs: 24 * HOUR })];
        await visitor.signIn();
        await visitor.button("Claim now").click();
        await visitor.panel(true, RUN_MS);
        await visitor.reads("Amber Tide: the store shows a captcha");
        await visitor.picture("a captcha on the page");
        // Away and back, as somebody who has to look something up.
        await visitor.button("Hide").click();
        await visitor.panel(false);
        await visitor.button("Show the store's window").click();
        await visitor.panel();
        const window = await user.window("Amber Tide");
        await visitor.clickOn(user, window, "I am human");
        await visitor.reads("Last check, less than an hour ago: claimed: Amber Tide", RUN_MS);
        await visitor.panel(false);
        deepEqual(store.orders, ["amber-tide"]);
    }),
    onPage("a captcha that a scheduled run met", { storage: due() }, async ({ store, user, visitor }) => {
        store.games = [epicGame("Winter Signal", { captchaMs: 24 * HOUR })];
        await visitor.signIn();
        await visitor.page.locator(".health-status").click({ timeout: RUN_MS });
        equal(await visitor.page.locator(".web-panel.is-open").count(), 0, "the store's window came up by itself");
        await visitor.picture("a captcha that a scheduled run met");
        await visitor.button("Try again").click();
        await visitor.panel();
        // Put away, and asked for again in the same place.
        await visitor.button("Hide").click();
        await visitor.panel(false);
        await visitor.page.locator(".health-status").click();
        await visitor.button("Try again").click();
        await visitor.panel();
        await visitor.clickOn(user, await user.window("Winter Signal"), "I am human");
        await visitor.reads("Last check, less than an hour ago: claimed: Winter Signal", RUN_MS);
        await visitor.panel(false);
        deepEqual(store.orders, ["winter-signal"]);
    }),
    // It waits from an earlier run, long enough ago for one more quiet try.
    onPage("a captcha that a scheduled run met, on a computer that is connected", {
        storage: due(),
        pending: { "p/winter-signal": { title: "Winter Signal", quiet_attempts: 1, last_attempt_at: Date.now() - 25 * HOUR, ends_at: Date.now() + 5 * 24 * HOUR } },
    }, async ({ store, app, visitor }) => {
        store.games = [epicGame("Winter Signal", { captchaMs: 24 * HOUR })];
        await visitor.signIn();
        await visitor.button("Add a computer").click();
        const link = await visitor.page.locator(".computer-link input").inputValue();
        const computer = await app.another();
        const { user } = computer;
        try {
            computer.start([], rested());
            const window = await user.window("Lootnap", 60_000);
            await user.click(window, "Use a Lootnap server");
            await user.type(window, "Link from the server's page", link);
            await user.click(window, "Connect");
            await user.reads(window, "Your server 127.0.0.1:5800 does the claiming", 60_000);
            // From here on this computer is the only one that shows anything of the server.
            await visitor.goAway();
            await user.click(window, "Needs captcha", RUN_MS);
            equal((await user.windows()).length, 1, "the store's window came up by itself");
            await computer.show("a captcha on a connected computer");
            await user.click(window, "Try again");
            // Not only there: behind the main window nobody would find it.
            const shop = await user.front("Winter Signal", 60_000);
            // The button is grey until the server's picture is there.
            await user.click(shop, "Paste", 60_000);
            await computer.show("the captcha's window on a connected computer");
            // Away, and asked for again: in the same place, and in the menu.
            // More than once: on Linux it was a matter of milliseconds whether it came back (`raise` in src/store_window.rs).
            for (let times = 0; times < 3; times++) {
                await user.leave(shop);
                await user.gone("Winter Signal");
                await user.click(window, "Needs captcha");
                await user.click(window, "Try again");
                await user.front("Winter Signal");
                await user.leave(shop);
                await user.gone("Winter Signal");
                await until("the item to choose", async () => (await user.menu()).some(({ label, isEnabled }) => label === "Claim Winter Signal" && isEnabled), 60_000, 1000);
                await user.choose("Claim Winter Signal");
                await user.front("Winter Signal");
            }
            await user.solveInPicture(shop, app.user, await app.user.window("Winter Signal"));
            await user.reads(window, "Check finished: claimed: Winter Signal.", RUN_MS);
            await user.gone("Winter Signal");
            deepEqual(store.orders, ["winter-signal"]);
        } catch (error) {
            // The report on a case that failed has only the other copy's.
            console.error(await user.describe());
            throw error;
        } finally {
            await computer.stop();
            await computer.remove();
        }
    }),
    onPage("a claim from a game's card that comes to nothing", { storage: { ...rested(), "local:epicGames": [listed("Cinder Vale")] } }, async ({ store, app, user, visitor }) => {
        store.games = [epicGame("Cinder Vale", { captchaMs: 24 * HOUR })];
        await visitor.signIn();
        await visitor.button("Free Games").click();
        await visitor.button("Claim").click();
        await visitor.panel(true, RUN_MS);
        await visitor.reads("Started");
        await visitor.button("Close window").click();
        await visitor.reads("a captcha needs you: Cinder Vale", RUN_MS);
        // The card has its button back.
        await visitor.button("Claim").click();
        await visitor.panel(true, RUN_MS);

        await visitor.goAway();
        // Lootnap notices within a second that nobody is there.
        await wait(2_000);
        process.kill([...user.processes].find(({ name }) => name === "claim").pid, "SIGKILL");
        await until("the end of the claim run", () => ![...user.processes].some(({ name }) => name === "claim"));
        await user.notice("The claim run stopped unexpectedly.", 15_000);
        await visitor.comeBack();
        await visitor.reads("The claim run stopped unexpectedly.");
        deepEqual(store.orders, []);
    }),
    onPage("a claim that ends while nobody is there", {}, async ({ store, user, visitor }) => {
        store.games = [epicGame("Juniper Road")];
        await visitor.signIn();
        await visitor.button("Claim now").click();
        await until("the claim run", () => [...user.processes].some(({ name }) => name === "claim"));
        await visitor.goAway();
        await user.notice("Check finished: claimed: Juniper Road.", RUN_MS);
        deepEqual(store.orders, ["juniper-road"]);
    }),
    onPage("a game that waits, on a phone", PHONE, async ({ store, app, user, visitor }) => {
        store.games = [epicGame("Hollow Tower", { captchaMs: 24 * HOUR, endsInDays: 1 })];
        const waiting = { title: "Hollow Tower", quiet_attempts: 3, last_attempt_at: Date.now() - HOUR, ends_at: Date.now() + 24 * HOUR };
        writeFileSync(join(app.dir, "pending.json"), JSON.stringify({ games: { "p/hollow-tower": waiting }, missed: {} }));
        await visitor.signIn();
        await visitor.reads("Hollow Tower waits for you", 60_000);
        await visitor.picture("a game waits on a phone");
        await visitor.button("Claim Hollow Tower").tap();
        await visitor.panel(true, RUN_MS);
        await visitor.reads("Hollow Tower: the store shows a captcha");
        const window = await user.window("Hollow Tower");
        await visitor.picture("a captcha on a phone");
        await visitor.clickOn(user, window, "I am human");
        await visitor.reads("claimed: Hollow Tower", RUN_MS);
        deepEqual(store.orders, ["hollow-tower"]);
    }),
    onPage("sign in to a store on a phone", { ...PHONE, storage: { ...rested(), "local:epicLoggedIn": false } }, async ({ store, app, user, visitor }) => {
        store.signedIn.delete("epic");
        let sizes = 0;
        visitor.page.on("websocket", (socket) => socket.on("framesent", ({ payload }) => payload[0] === SET_DESKTOP_SIZE && sizes++));
        await visitor.signIn();
        await visitor.page.locator("li", { hasText: "Epic Games" }).getByRole("button", { name: "Sign in" }).tap();
        await visitor.panel();
        const window = await user.window("Sign in to Epic Games");
        await user.reads(window, "Password");
        // A part of a pixel left over made noVNC ask for a new size for as long as the window was open.
        await visitor.page.waitForTimeout(3000);
        const asked = sizes;
        ok(asked > 0, "the desktop was never asked for the panel's size");
        await visitor.page.waitForTimeout(2000);
        equal(sizes, asked, "the desktop is asked for a new size again and again");
        for (const [field, text] of [["Email Address", ACCOUNT.email], ["Password", ACCOUNT.password]]) {
            await visitor.clickOn(user, window, field);
            await user.holds(window, field, "");
            await visitor.button("Keyboard").tap();
            // As a phone's keyboard gives it to the page: letter by letter, and no keys.
            for (const letter of text) await visitor.page.keyboard.insertText(letter);
            await user.holds(window, field, text);
        }
        await visitor.picture("a sign-in on a phone");
        await visitor.clickOn(user, window, "Continue");
        await visitor.panel(false, 60_000);
        equal(app.stored()["local:epicLoggedIn"], true);
    }),
    onPage("paste with the keyboard, also on a Mac", { storage: { ...rested(), "local:epicLoggedIn": false } }, async ({ store, user, visitor }) => {
        store.signedIn.delete("epic");
        await visitor.context.grantPermissions(["clipboard-read", "clipboard-write"]);
        // What noVNC knows a Mac by.
        await visitor.context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
        await visitor.signIn();
        await visitor.page.locator("li", { hasText: "Epic Games" }).getByRole("button", { name: "Sign in" }).click();
        await visitor.panel();
        const window = await user.window("Sign in to Epic Games");
        await user.reads(window, "Password");
        const { keyboard } = visitor.page;
        await visitor.clickOn(user, window, "Email Address");
        await user.holds(window, "Email Address", "");
        await visitor.page.evaluate((text) => navigator.clipboard.writeText(text), ACCOUNT.email);
        await keyboard.press("Control+v");
        await user.holds(window, "Email Address", ACCOUNT.email);

        await visitor.clickOn(user, window, "Password");
        await user.holds(window, "Password", "");
        await keyboard.down("Meta");
        await keyboard.press("v");
        // Only a real Mac's browser pastes at Command+V.
        await visitor.page.evaluate((text) => {
            const clipboardData = new DataTransfer();
            clipboardData.setData("text/plain", text);
            document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
        }, ACCOUNT.password);
        await keyboard.up("Meta");
        await user.holds(window, "Password", ACCOUNT.password);
    }),
    onPage("a computer that is connected", {}, async ({ store, app, visitor }) => {
        store.games = [epicGame("Lantern Keeper")];
        await visitor.signIn();
        await visitor.button("Add a computer").click();
        const link = await visitor.page.locator(".computer-link input").inputValue();
        await visitor.picture("a link for a computer");

        const computer = await app.another();
        const { user } = computer;
        try {
            // It has claimed by itself until now: one of the two from before there was a list.
            const claimed = { ...listed("Moonlit Orchard"), claimedAt: "2026-12-01T12:00:00.000Z" };
            const run = computer.start([], { ...rested(), "local:counter": 2, "local:claimHistory": [claimed] });
            const own = await user.window("Lootnap", 60_000);
            await user.reads(own, "2 games claimed");
            await user.click(own, "Use a Lootnap server");
            await user.type(own, "Link from the server's page", `${link}0`);
            await user.click(own, "Connect");
            await user.reads(own, "That is no link to connect with.");
            await user.type(own, "Link from the server's page", link);
            await computer.show("connect to a server");
            await user.click(own, "Connect");

            // The very window that was open before, with the same page in it: only its last setting is another.
            const window = own;
            await user.reads(window, "Your server 127.0.0.1:5800 does the claiming", 60_000);
            await user.reads(window, "Free Games");
            await user.reads(window, "Start at login");
            await user.reads(window, "2 games claimed");
            await visitor.reads("0 games claimed");
            const isTheSame = async () => {
                const windows = await user.windows();
                equal(windows.length, 1);
                deepEqual([windows[0].id, windows[0].title, windows[0].process === own.process], [own.id, "Lootnap", true]);
            };
            await isTheSame();
            const page = await user.read(window);
            // The last two are in the menu that only a browser's page has.
            for (const other of ["Add a computer", "Use a Lootnap server", "Not signed in yet", "Sign in again"]) ok(!page.includes(other), other);
            await computer.show("the window of a connected computer");
            // The user likes that page more, in the same window, and then changes their mind.
            await user.click(window, "Wide layout");
            await user.reads(window, "Not signed in yet", 60_000);
            await isTheSame();
            await computer.show("the wide window of a connected computer");
            await user.click(window, "Wide layout");
            await until("the ordinary page", async () => {
                const page = await user.read(window);
                return page.includes("Wide layout") && !page.includes("Not signed in yet");
            }, 60_000);
            await isTheSame();
            await computer.show("the ordinary window again");
            await visitor.button("Add a computer").waitFor();
            await visitor.page.getByRole("button", { name: /^Remove / }).waitFor();

            const menuSays = (text) => until(`"${text}" in the menu`, async () => (await user.menu()).some(({ label }) => label.includes(text)), 60_000, 1000);
            await menuSays("Connected to 127.0.0.1:5800");
            // A store's window is one of its own, as without a server. The button is grey until the desktop's picture is there.
            await user.choose("Open store", "Epic Games");
            const shop = await user.window("Epic Games", 60_000);
            await user.click(shop, "Paste", 60_000);
            await computer.show("a store's window on a connected computer");
            await user.close(shop);
            await user.gone("Epic Games");
            await visitor.panel(false);
            await isTheSame();
            // The window is gone before its process is, and Lootnap refuses a claim until then. The browser's page says this only afterwards.
            await visitor.reads("No run yet");

            await user.click(window, "Claim now");
            await user.reads(window, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            deepEqual(store.orders, ["lantern-keeper"]);
            await menuSays("claimed: Lantern Keeper");
            // Both of them: how many, and which.
            await user.click(window, "3 games claimed");
            await user.reads(window, "Moonlit Orchard");
            await user.reads(window, "Lantern Keeper");
            await computer.show("what a connected computer and its server have claimed");
            await user.click(window, "Settings");
            ok(![...user.processes].some(({ name }) => name === "claim"), "the computer claimed too");
            await user.click(window, "GitHub");
            await until("the computer's browser", () => user.opened.some((address) => address.startsWith("https://github.com/")));

            await visitor.page.getByRole("button", { name: /^Remove / }).click();
            await user.reads(window, "This computer was removed on the server's page.");
            await menuSays("This computer was removed on the server's page");
            await user.choose("Disconnect from 127.0.0.1:5800", "Disconnect, and claim on this computer again");
            await user.reads(window, "Use a Lootnap server", 60_000);
            await isTheSame();

            // Once more, and this time the window's own button ends it.
            await visitor.button("Add a computer").click();
            const secondLink = await visitor.page.locator(".computer-link input").inputValue();
            await user.click(window, "Use a Lootnap server");
            await user.type(window, "Link from the server's page", secondLink);
            await user.click(window, "Connect");
            await user.reads(window, "Your server 127.0.0.1:5800 does the claiming", 60_000);
            // Scrolls to it, for the picture.
            await user.place(window, "Disconnect");
            await computer.show("the settings of a connected computer");
            await user.click(window, "Disconnect");
            await user.reads(window, "Use a Lootnap server", 60_000);
            await isTheSame();
            await user.choose("Quit");
            equal(await run.ended, 0);
        } catch (error) {
            // The report on a case that failed has only the other copy's.
            console.error(await user.describe());
            throw error;
        } finally {
            await computer.stop();
            await computer.remove();
        }
    }),
    onPage("a window the user closes, and a bug report", {}, async ({ store, user, visitor }) => {
        // As Safari does it: a tab opens only straight from the click.
        await visitor.page.addInitScript(() => {
            const open = window.open;
            window.open = (...what) => (window.event ? open.apply(window, what) : null);
        });
        await visitor.context.route("https://github.com/**", (route) => route.fulfill({ body: "" }));
        await visitor.signIn();
        await visitor.button("Open Epic Games").click();
        await visitor.panel();
        await user.window("epicgames.com");
        await visitor.button("Close window").click();
        await visitor.panel(false);
        await until("no store's window", async () => (await user.windows()).length === 0);

        await visitor.button("Report a bug").first().click();
        await visitor.page.getByLabel("What happened?").fill("The lantern went out.");
        await visitor.picture("a bug report on the page");
        await visitor.context.route("https://formspree.io/**", (route) => route.abort(), { times: 1 });
        await visitor.button("Send report").click();
        await visitor.reads("Couldn't send the report.");
        const [tab] = await Promise.all([visitor.page.waitForEvent("popup"), visitor.button("Report on GitHub instead").click()]);
        await tab.waitForURL(/^https:\/\/github\.com\/leow427\/Lootnap\/issues\/new\?.*lantern/);
        await tab.close();
        await visitor.button("Send report").click();
        await visitor.reads("Sent. Thank you for the report.");
        equal(store.reports.length, 1);
        ok(store.reports[0].message.includes("The lantern went out."));
    }),
];
