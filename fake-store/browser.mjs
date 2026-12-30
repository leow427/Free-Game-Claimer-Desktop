// The browser a person looks at Lootnap's page with, for the container's cases: a real one that shows nothing. It goes the whole way, past
// the page's login and through the picture of a store's window to that window itself.

import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { chromium } from "playwright-core";
import { until } from "./user.mjs";

const ADDRESS = "https://127.0.0.1:5800/";
const pictures = join(import.meta.dirname, "..", "target", "fake-store-pictures");

export class Visitor {
    /** With the page of `app` in front of them, still at its login. `kind`: what Playwright's newContext takes, such as a phone's screen. */
    static async arrive(app, kind) {
        const visitor = new Visitor();
        // The page itself sends a bug report, so whatever is not the page's goes to the fake store's proxy.
        const proxy = { server: `http://127.0.0.1:${app.server.port}`, bypass: "127.0.0.1" };
        // Its own sandbox needs rights a container does not have.
        visitor.browser = await chromium.launch({ chromiumSandbox: false, proxy });
        visitor.context = await visitor.browser.newContext({ ignoreHTTPSErrors: true, viewport: { width: 1440, height: 900 }, ...kind });
        visitor.context.setDefaultTimeout(20_000);
        visitor.complaints = [];
        await visitor.comeBack();
        return visitor;
    }

    /** After `goAway` the login still counts. */
    async comeBack() {
        this.page = await this.context.newPage();
        this.page.on("pageerror", ({ message }) => this.complaints.push(message));
        await this.page.goto(ADDRESS);
    }

    goAway = () => this.page.close();

    /** Another tab in front of the page, or the page again. A browser without a screen shows all its pages at once, so the page is told. */
    look = (isLooking) => this.page.evaluate((isLooking) => {
        Object.defineProperty(document, "hidden", { configurable: true, get: () => !isLooking });
        Object.defineProperty(document, "visibilityState", { configurable: true, get: () => (isLooking ? "visible" : "hidden") });
        document.dispatchEvent(new Event("visibilitychange"));
        window.dispatchEvent(new Event(isLooking ? "focus" : "blur"));
    }, isLooking);

    async signIn(password = process.env.WEB_AUTHENTICATION_PASSWORD) {
        await this.page.getByLabel("Password").fill(password);
        await this.page.getByRole("button", { name: "Sign in" }).click();
    }

    button = (name) => this.page.getByRole("button", { name, exact: true });

    /** Once the page has that text. */
    reads = (text, timeout) => this.page.getByText(text).filter({ visible: true }).first().waitFor({ timeout });

    /** Once the store's window is there to use, or gone. */
    panel = (isOpen = true, timeout) => this.page.locator(isOpen ? ".web-panel.is-open canvas" : ".web-panel:not(.is-open)").waitFor({ state: isOpen ? "visible" : "attached", timeout });

    /** Clicks on `name` in the store's window as a person would: once its picture is there, and neither slides nor changes its size. */
    async clickOn(user, window, name) {
        let before;
        const [x, y] = await until(`"${name}" to hold still`, async () => {
            const place = await user.place(window, name);
            const now = await this.page.locator(".web-screen.is-live canvas").evaluate((canvas, { x, y }) => {
                const { left, top } = canvas.getBoundingClientRect();
                const { clientWidth, clientHeight } = canvas.parentElement;
                return canvas.width === clientWidth && canvas.height === clientHeight && [left + x, top + y];
            }, place);
            await this.page.waitForTimeout(300);
            const isStill = now && String(now) === String(before);
            before = now;
            return isStill && now;
        });
        await this.page.mouse.click(x, y);
    }

    async picture(name) {
        mkdirSync(pictures, { recursive: true });
        // What slides or fades has come to rest.
        await this.page.waitForTimeout(800);
        await this.page.screenshot({ path: join(pictures, `${name.replaceAll(/\W+/g, "-")}.png`) });
    }

    leave = () => this.browser.close();
}
