// Upstream's content scripts by the id their registration has (utils/runtimeContentScripts.ts).
import epic from "@/entrypoints/epic.content.ts";
import fabCheckoutTab from "@/entrypoints/fabCheckoutTab.ts";
import gog from "@/entrypoints/gog.content.ts";
import indiegala from "@/entrypoints/indiegala.content.ts";
import indiegalaWheel from "@/entrypoints/indiegalaWheel.content.ts";
import legacygames from "@/entrypoints/legacygames.content.ts";
import microsoft from "@/entrypoints/microsoft.content.ts";
import primegaming from "@/entrypoints/primegaming.content.ts";
import steam from "@/entrypoints/steam.content.ts";

export const contentScripts = { epic, steam, gog, indiegala, indiegalaWheel, primegaming, microsoft, legacygames };

// Upstream's background adds these to a page of its own by hand, by their file's name.
export const addedScripts = { fabCheckoutTab };
