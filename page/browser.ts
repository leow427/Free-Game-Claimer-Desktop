// Stands in for `wxt/browser`: the part of the extension API that epic.content.ts and its imports use.
import catalog from "@/public/_locales/en/messages.json";
import { addContentListener, request } from "./bridge";

type CatalogEntry = { message: string; placeholders?: object };

export const browser = {
    runtime: {
        sendMessage: (message: unknown): Promise<unknown> => request("message", { message }),
        onMessage: { addListener: addContentListener },
    },
    i18n: { getMessage },
};

// The keys the content script shows (captchaNotice, captchaTabTitle, epicActionNotice, healthAction) have no
// placeholders, so none are filled in: a key that needs them fails loudly rather than showing "$1".
function getMessage(key: string, substitutions?: string | string[]): string {
    const entry = (catalog as Record<string, CatalogEntry | undefined>)[key];
    if (!entry) return "";
    if (entry.placeholders || substitutions !== undefined) {
        throw new Error(`fgcd's i18n stand-in does not fill placeholders (${key})`);
    }
    return entry.message;
}
