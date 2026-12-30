// While a game waits for the user, the look at Epic's sign-in opens that game's page (src/claim/sign_ins.rs), and this says what the page
// shows, read as upstream's claim reads it. It only reads: the user may have claimed the game somewhere else.
import { waitForClaimablePage } from "@/entrypoints/utils/epicClaimStart.ts";
import { BUILT_IN_EPIC_LABELS } from "@/entrypoints/utils/epicLabels.ts";
import { type EpicPageState, readEpicPage } from "@/entrypoints/utils/epicPageState.ts";
import { wait, waitForPageLoad } from "@/entrypoints/utils/helpers.ts";
import { request } from "./handle";

// As in upstream's epic.content.ts.
const TIMEOUTS = { pageMs: 15_000, loadingMs: 45_000 };
// Something else on the page that is owned, an add-on, can say "In Library" before the game's own button is there.
const READ_AGAIN_MS = 3_000;

const read = (): EpicPageState => readEpicPage(document, BUILT_IN_EPIC_LABELS);

export default {
    async main(): Promise<void> {
        await waitForPageLoad();
        const waitForUser = async (check: EpicPageState): Promise<EpicPageState> => check;
        let page = await waitForClaimablePage({ read, wait, now: Date.now, waitForUser }, TIMEOUTS);
        if (page.kind === "owned") {
            await wait(READ_AGAIN_MS);
            page = read();
        }
        await request("epicPage", { value: page.kind });
    },
};
