// Upstream notes a code only once the page that redeems it has tried, and a gift won on IndieGala's wheel only once its page
// has shown the key. When that page dies before, nobody knows that there was one. So both go on upstream's own list first, and
// upstream's later note replaces that one or takes it away.
import { dropPendingRedemption, savePendingRedemption, type PendingRedemption } from "@/entrypoints/utils/pendingRedemptions.ts";
import { isIndieGalaGiftUrl, recordUnreadGiftKey } from "@/entrypoints/utils/steamKeyFlow.ts";

export const keepCode = (code: Omit<PendingRedemption, "addedAt">): Promise<boolean> =>
    savePendingRedemption({ ...code, addedAt: new Date().toISOString() });

export async function keepGift(url: string): Promise<void> {
    if (isIndieGalaGiftUrl(url)) await recordUnreadGiftKey("Steam key (IndieGala Wheel of Fortune)", url, "pendingReasonGiftPageNotOpened");
}

// Before upstream hears of the gift's keys, each of which it puts on the list by itself.
export async function dropGift(message: any, sender: { url?: string }): Promise<void> {
    if (message?.action === "giftKeysRead" && isIndieGalaGiftUrl(sender.url)) await dropPendingRedemption(sender.url!);
}
