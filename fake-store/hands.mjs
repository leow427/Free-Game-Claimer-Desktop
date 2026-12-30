// Runs in a page of the app: what a person can read there and click on. Only what is on the screen counts, so a button
// behind a banner or out of reach is none.

/** One function, since its text is what goes into the page. */
export function page([hand, ...args]) {
    const squeeze = (text) => (text ?? "").replace(/\s+/g, " ").trim();
    const isSeen = (element) => element.checkVisibility({ visibilityProperty: true, opacityProperty: true });

    /** The page and the frames in it that belong to the same site. The captcha's does not, see `click`. */
    const documents = (from) => [from, ...Array.from(from.querySelectorAll("iframe")).filter(isSeen).flatMap((frame) => {
        try {
            return frame.contentDocument ? documents(frame.contentDocument) : [];
        } catch {
            return [];
        }
    })];
    const all = (selector) => documents(document).flatMap((one) => Array.from(one.querySelectorAll(selector))).filter(isSeen);

    /** Whether a click at its middle would meet it, in its own page and in each page around that. */
    const isInReach = (element) => {
        element.scrollIntoView({ block: "nearest", inline: "nearest" });
        const { left, top, width, height } = element.getBoundingClientRect();
        const met = element.ownerDocument.elementFromPoint(left + width / 2, top + height / 2);
        const isMet = met !== null && (element.contains(met) || met.contains(element));
        const frame = element.ownerDocument.defaultView.frameElement;
        return isMet && (frame === null || isInReach(frame));
    };

    const labelOf = (element) => squeeze(element.getAttribute("aria-label") || element.innerText || element.value || element.title);
    const fieldNames = (field) => [field.placeholder, field.name, field.getAttribute("aria-label"), ...Array.from(field.labels ?? [], ({ innerText }) => innerText)].map(squeeze);

    const does = {
        read: () => documents(document).map(({ body }) => squeeze(body?.innerText)).join(" "),
        click(label) {
            // IndieGala's header has a link with the same word as the button of its form.
            const buttons = all("button, label, summary, [role=button], [role=switch], [role=tab], input[type=submit], input[type=checkbox]");
            const found = [...buttons, ...all("a")].find((element) => labelOf(element) === label && !element.disabled && isInReach(element));
            found?.click();
            if (found) return true;
            // A page cannot reach into the captcha's frame, not even the test user's hands: the fake one clicks for them.
            const captchas = label === "I am human" ? all('iframe[src*="hcaptcha.com"]') : [];
            // One that is still loading would not hear it.
            const captcha = captchas.find((frame) => frame.getBoundingClientRect().width > 0 && !("loading" in frame.dataset) && isInReach(frame));
            captcha?.contentWindow.postMessage("click", "*");
            return Boolean(captcha);
        },
        /** Its middle, for a click that takes the whole way of a person's. In the container the page then fills the screen. */
        place(name) {
            const captchas = name === "I am human" ? all('iframe[src*="hcaptcha.com"]') : [];
            const others = all("input, textarea, button").filter((element) => labelOf(element) === name || fieldNames(element).includes(name));
            const found = [...captchas, ...others].find((element) => element.getBoundingClientRect().width > 0 && isInReach(element));
            if (!found) return null;
            let { left, top, width, height } = found.getBoundingClientRect();
            // The checkout is a frame in the game's page, and counts from its own corner.
            for (let frame = found; (frame = frame.ownerDocument.defaultView.frameElement); ) {
                const around = frame.getBoundingClientRect();
                left += around.left + frame.clientLeft;
                top += around.top + frame.clientTop;
            }
            // The captcha's button is in the upper part of its frame.
            return { x: left + width / 2, y: top + (captchas.includes(found) ? 95 : height / 2) };
        },
        /** Clicks on the captcha in the server's picture of a store's window, once it is to be seen there. `x` and `y`: its `place` in that window. */
        clickInPicture({ x, y }) {
            const [canvas] = all(".web-screen.is-live canvas");
            // Beside the button the captcha is white, and the checkout around it is not.
            const isThere = canvas && canvas.getContext("2d").getImageData(x - 150, y, 1, 1).data.slice(0, 3).every((part) => part > 250);
            if (!isThere || !isInReach(canvas)) return false;
            const { left, top, width } = canvas.getBoundingClientRect();
            const scale = width / canvas.width;
            const at = { clientX: left + x * scale, clientY: top + y * scale, bubbles: true, cancelable: true };
            for (const [kind, buttons] of [["mousemove", 0], ["mousedown", 1], ["mouseup", 0]]) canvas.dispatchEvent(new MouseEvent(kind, { ...at, buttons }));
            return true;
        },
        /** What is in that field, once the cursor is in it too. */
        typed(name) {
            const field = all("input, textarea").find((field) => fieldNames(field).includes(name));
            return field && field === field.ownerDocument.activeElement ? field.value : null;
        },
        type(name, text) {
            const field = all("input, textarea").find((field) => fieldNames(field).includes(name) && isInReach(field));
            if (!field) return false;
            field.focus();
            // As typed, also for a page that listens to its fields.
            Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value").set.call(field, text);
            field.dispatchEvent(new Event("input", { bubbles: true }));
            field.dispatchEvent(new Event("change", { bubbles: true }));
            return true;
        },
    };
    return does[hand](...args);
}
