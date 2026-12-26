// The browser a person looks at FGCD's page with, for the container's cases: a real one that shows nothing. It goes the whole way, past
// the page's login and through the picture of a store's window to that window itself.

import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { chromium } from "playwright-core";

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

    async signIn(password = process.env.WEB_AUTHENTICATION_PASSWORD) {
        await this.page.getByLabel("Password").fill(password);
        await this.page.getByRole("button", { name: "Sign in" }).click();
    }

    button = (name) => this.page.getByRole("button", { name, exact: true });

    /** Once the page has that text. */
    reads = (text, timeout) => this.page.getByText(text).filter({ visible: true }).first().waitFor({ timeout });

    /** Once the store's window is there to use, or gone. */
    panel = (isOpen = true, timeout) => this.page.locator(isOpen ? ".web-panel.is-open canvas" : ".web-panel:not(.is-open)").waitFor({ state: isOpen ? "visible" : "attached", timeout });

    /** Clicks on that place of the container's screen, where it is in the page. */
    async clickAt({ x, y }) {
        const canvas = this.page.locator(".web-panel canvas");
        const { x: left, y: top, width } = await canvas.boundingBox();
        const scale = width / await canvas.evaluate((element) => element.width);
        await this.page.mouse.click(left + x * scale, top + y * scale);
    }

    async picture(name) {
        mkdirSync(pictures, { recursive: true });
        // What slides or fades has come to rest.
        await this.page.waitForTimeout(800);
        await this.page.screenshot({ path: join(pictures, `${name.replaceAll(/\W+/g, "-")}.png`) });
    }

    leave = () => this.browser.close();
}
