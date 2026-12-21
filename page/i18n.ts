// `browser.i18n`, for the content scripts and the background.
// shortcut: English only, since every store page would carry all 17 catalogs; let Rust pass the user's catalog in
// when FGCD itself is translated.
import catalog from "@/public/_locales/en/messages.json";

type CatalogEntry = { message: string; placeholders?: Record<string, { content: string }> };

export const i18n = {
    getUILanguage: (): string => "en",
    getMessage(key: string, substitutions: string | string[] = []): string {
        const entry = (catalog as Record<string, CatalogEntry | undefined>)[key];
        const values = [substitutions].flat();
        const numbered = (text: string) => text.replace(/\$(\d)/g, (_, digit) => values[Number(digit) - 1] ?? "");
        return (entry?.message ?? "").replace(/\$(\w+)\$|\$(\d)/g, (part, name) =>
            name ? numbered(entry?.placeholders?.[name.toLowerCase()]?.content ?? part) : numbered(part));
    },
};
