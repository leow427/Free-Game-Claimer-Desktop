// Upstream notes a gift won on IndieGala's wheel only once its page has shown the key. When that page dies before, nobody knows
// that there was one. So it goes on upstream's own list of codes first, and upstream's later note replaces that one.
import { dropPendingRedemption } from "@/entrypoints/utils/pendingRedemptions.ts";
import { isIndieGalaGiftUrl, recordUnreadGiftKey } from "@/entrypoints/utils/steamKeyFlow.ts";

export async function keepGift(url: string): Promise<void> {
    if (isIndieGalaGiftUrl(url)) await recordUnreadGiftKey("Steam key (IndieGala Wheel of Fortune)", url, "pendingReasonGiftPageNotOpened");
}

// Before upstream hears of the gift's keys, each of which it puts on the list by itself.
export async function dropGift(message: any, sender: { url?: string }): Promise<void> {
    if (message?.action === "giftKeysRead" && isIndieGalaGiftUrl(sender.url)) await dropPendingRedemption(sender.url!);
}
