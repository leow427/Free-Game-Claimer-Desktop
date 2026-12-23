// The bundle every store page gets as an initialization script, so it starts at document start on each page load.
import { Platforms } from "@/entrypoints/enums/platforms.ts";
import { detectAndRecordLoginState } from "@/entrypoints/utils/loginState.ts";
import { contentScripts } from "./content-scripts";
import { asksSignIn } from "./handle";
import { type ContentScript, runContentScripts } from "./run-scripts";

const MAX_ASKS = 12;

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

// WebView2 also gives a main-frame script to the frames; those have their own bundle (frame.ts).
if (window === window.top) runContentScripts(asksSignIn() ? { ...contentScripts, primegaming } : contentScripts);
