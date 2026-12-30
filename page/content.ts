// The bundle every store page gets as an initialization script, so it starts at document start on each page load.
import { Platforms } from "@/entrypoints/enums/platforms.ts";
import { fabRequestInMainWorld } from "@/entrypoints/utils/fabPageRequest.ts";
import { wait } from "@/entrypoints/utils/helpers.ts";
import { detectAndRecordLoginState, recordLoginState } from "@/entrypoints/utils/loginState.ts";
import { addedScripts, contentScripts } from "./content-scripts";
import epicOwned from "./epic-owned";
import { asksSignIn } from "./handle";
import { type ContentScript, runContentScripts } from "./run-scripts";

const MAX_ASKS = 12;
const FAB_ASK_EVERY_MS = 5_000;

// Upstream waits 5 s for the page to say, and Amazon's can take longer to render.
async function askSignIn(): Promise<void> {
    for (let asked = 0; asked < MAX_ASKS; asked++) {
        if ((await detectAndRecordLoginState(Platforms.PrimeGaming)) !== null) return;
    }
}

// The other stores' scripts record the sign-in as they start; this one waits for the background to ask.
const primegaming: ContentScript = {
    main(context) {
        void askSignIn();
        return contentScripts.primegaming.main(context);
    },
};

// No script of upstream's says on fab.com whether the user is signed in: its background asks when it claims. The same request
// of upstream's own, which only reads. An answer without that field says nothing.
async function askFabSignIn(): Promise<void> {
    for (let asked = 0; asked < MAX_ASKS; asked++) {
        const { status, body } = await fabRequestInMainWorld({ kind: "account" });
        const isSignedIn = status === 200 && typeof (body as { hasAcceptedBuyerTos?: unknown } | null)?.hasAcceptedBuyerTos === "string";
        if (isSignedIn || status === 401) await recordLoginState(Platforms.Fab, isSignedIn);
        if (isSignedIn) return;
        await wait(FAB_ASK_EVERY_MS);
    }
}

// WebView2 also gives a main-frame script to the frames; those have their own bundle (frame.ts).
if (window === window.top) {
    // It runs only where Rust registers it.
    const scripts = { ...contentScripts, epicOwned };
    runContentScripts(asksSignIn() ? { ...scripts, primegaming } : scripts, addedScripts);
    if (asksSignIn() && location.origin === "https://www.fab.com") void askFabSignIn();
}
