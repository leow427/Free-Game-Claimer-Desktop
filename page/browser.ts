// Stands in for `wxt/browser` in the content scripts: the part of the extension API they use.
import { addContentListener, request } from "./handle";
import { i18n } from "./i18n";

export const browser = {
    runtime: {
        sendMessage: (message: unknown): Promise<unknown> => request("message", { message }),
        onMessage: { addListener: addContentListener },
    },
    i18n,
};
