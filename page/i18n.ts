// `browser.i18n`, for the content scripts, the background and the main window.
// shortcut: English only, since every store page would carry every catalog; let Rust pass the user's catalog in
// when Lootnap itself is translated.
import catalog from "@/public/_locales/en/messages.json";

type CatalogEntry = { message: string; placeholders?: Record<string, { content: string }> };

export const createI18n = (messages: Record<string, CatalogEntry | undefined>) => ({
    getUILanguage: (): string => "en",
    getMessage(key: string, substitutions: string | string[] = []): string {
        const entry = messages[key];
        const values = [substitutions].flat();
        const numbered = (text: string) => text.replace(/\$(\d)/g, (_, digit) => values[Number(digit) - 1] ?? "");
        // Upstream's own name, as in its notice about a captcha on a store's page. No text is about the extension itself.
        const message = (entry?.message ?? "").replaceAll("Free Game Claimer", "Lootnap");
        return message.replace(/\$(\w+)\$|\$(\d)/g, (part, name) =>
            name ? numbered(entry?.placeholders?.[name.toLowerCase()]?.content ?? part) : numbered(part));
    },
});

export const i18n = createI18n(catalog);
