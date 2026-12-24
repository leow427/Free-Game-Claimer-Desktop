// Steam's store. Upstream reads its list in every run, also with Steam switched off.

export function steam() {
    return {
        // It has nothing free here.
        "store.steampowered.com": () => ({
            html: '<!DOCTYPE html><title>Steam Search</title><div id="global_actions"></div><div id="search_results"><div id="search_result_container"></div></div>',
        }),
    };
}
