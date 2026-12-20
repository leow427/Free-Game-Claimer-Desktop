// The current free games, as background.ts's getEpicGamesList reads them from EPIC_API_URL, without its extras
// (mobile giveaways, store search). Runs on a store.epicgames.com page, which the API answers.
import { EPIC_API_URL, formatEpicFreeGame, partitionEpicPromotions } from "@/entrypoints/utils/epicGames.ts";
import type { EpicElement } from "@/entrypoints/types/epicGame.ts";

// Taken at document start, before Epic's scripts can wrap it.
const pageFetch = window.fetch.bind(window);

export async function listEpicFreeGames(): Promise<Array<{ title: string; link: string }>> {
    const response = await pageFetch(EPIC_API_URL);
    if (!response.ok) throw new Error(`Epic's free-games API answered ${response.status}`);
    const data = await response.json();
    const games: EpicElement[] | undefined = data?.data?.Catalog?.searchStore?.elements;
    if (!Array.isArray(games)) throw new Error("Epic's free-games API answered without a game list");
    const { current } = partitionEpicPromotions(games);
    return current.map((game) => formatEpicFreeGame(game, false)).map(({ title, link }) => ({ title, link }));
}
