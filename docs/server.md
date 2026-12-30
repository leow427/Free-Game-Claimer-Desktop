# A computer connected to a Lootnap server

Lootnap in its container ([container.md](container.md)) is the server. Lootnap on a Mac or a PC can be connected to it: then it shows and controls the
server, says what the server has to say, and claims nothing itself. "Decided" is the owner's word. The rest was chosen while building it, and
can still be changed.

## Decided (the owner, Dec 29 2026)

- A server that is always on does the claiming. Other computers see what it claimed and control it, without running the real thing.
- **A connected computer never claims.** Also not while its server is away.
- The computer knows whether its server is alive.
- The server is the container and nothing else. A Mac or a PC as the server was dropped the same day: only the container can show a store's window to
  somebody who is not in front of it.
- A computer is connected by the server's address and a link that counts once. Not by a code as RustDesk has it.
- **Lootnap's window on a connected computer looks as it did before, and is the same window.** The first version opened the wide page of a browser in a new
  one. Whoever likes that page more can have it, with a switch in the settings, and it comes in the same window too.

## Why an address and not a code

A code such as RustDesk's does two things: it finds the machine, and it proves that you may use it. For the first somebody has to run a server
that knows all the machines, and that passes everything on where two of them do not reach each other. That would be ours, for as long as anybody uses
Lootnap, and the README's promise that Lootnap sends nothing to anyone else would be over. Whoever wants to reach their home from outside has a way
already, such as Tailscale, and for Lootnap that is one more address.

So the address finds the server, and the link only has to prove something.

## How it works

```
Lootnap on a computer                                             the container
  its window  --->  127.0.0.1, a port of its own  --- HTTPS --->  /computer/...  --->  the page, as a browser gets it
  its icon    ----------------------------------- HTTPS --->      /computer/call      "status", every 30 s
```

### The link

`https://192.168.1.5:5800/#connect=<word>.<fingerprint>`, made by "Add a computer" in the settings of the server's page. On the computer it goes
into "Use a Lootnap server", also in the settings, or into `lootnap connect LINK`.

- **The address** is the one the user has the page open at, so it is one that works for them: an IP address, a name, a tailnet's name or a reverse
  proxy. They can change it in the link before they use it.
- **The word** is random, counts once and for ten minutes, and is forgotten when the page's process ends.
- **The fingerprint** is that of the server's certificate. The container makes its own, which no computer trusts by itself, and this is how Lootnap knows it is
  the right one. A certificate that the computer trusts anyway, as a reverse proxy's, is fine too.

What follows `#` is not sent by a browser, so the link opened in one is only the server's page.

### The key

For the word the computer gets a key of its own, 256 random bits. The server keeps only its hash (`computers.json`), the computer has it in
`server.json`, readable for its user only. **It is as good as the password of the server's page,** except that it cannot add or remove computers. The name on
the page is what the computer calls itself.

**A computer that is removed on the page is out at once,** also one that was stolen and is looking at a store's window. The web server asks for the key only
when a connection begins, and that window's picture is one that lasts for days. So it goes through Lootnap (`src/desktop.rs`), which ends all of them when a
computer is removed. The others come back by themselves a second later, and are asked for their key again.

### Everything under /computer/

The page's login is a cookie of the base image's. A computer has none, so the container's web server has a second way in, `/computer/`. It asks
Lootnap whether the key is good and then leads to the very same page, calls and picture of a store's window. That picture needs two folders of the base's:
`core` of noVNC, and `vendor` with what `core` loads. The first way stays as it was.
Only `/computer/pair`, where the word is exchanged for the key, needs neither.

### The window

The window of a connected computer is the one it had before, and looks the same: connecting and disconnecting change where its page comes from
(`Shown` in `src/window.rs`), while it is open. Only the last group of the settings is another. It says which server does the claiming, with the
button "Disconnect" beside it.

**"Wide layout"** in that group shows the page of a browser instead, with its menu of the stores beside it, and makes the window wide enough for it. A store's window
then comes up in that page and not in one of its own. The choice is this computer's: it is in its `server.json` (`is_wide`), so a changed one is another
connection, for which the window already loads its page anew. The next connection starts without it. The same switch leads back.

What it shows is the server's, not the computer's own Lootnap. So it always fits the server's version, and whatever the extension
gets is there once the server has it (the main rule in [AGENTS.md](../AGENTS.md)). Lootnap's page exists twice, then: in a browser it is wide and has a menu
beside it (`page/web.ts`), since there is no icon with one. A computer has that icon, so for its key the same addresses give the ordinary window's page
(`page/window.ts` with `page/computer.ts`), and that of a browser at `/computer/wide`.

**A store's window** is on the server's desktop, and on the computer it opens as a window of its own as well (`page/store.tsx`), as soon as one there needs the
user. It goes by itself when none does any more. Whoever closes it closes the one on the server. A click in the menu or in Lootnap's window is what opens it, or
opening Lootnap while a captcha waits: nothing comes up on a computer whose Lootnap is closed, but the notification does.

**Of the computer itself** are Start at login, the names of its icon and its clock. They come after the server's values, in `/own.js`.

So do **the games it had claimed itself**: how many, and its list. The window adds them to the server's, or the number at its top would start again at 0 (the
owner, Dec 29 2026). It only shows them so (`page/window-own-claims.ts`): the server goes by its own list when it claims, and its page in a browser counts only
what it claimed. A game that both have is listed once.

A webview refuses the container's certificate, and Tauri has no way to say which one is right. So Lootnap listens at 127.0.0.1 while its window is open, and
passes everything on to the server, with the key (`src/server/tunnel.rs`). Other programs and websites can reach that port too, so it answers only the window: that one
starts with a random word in its address and has a cookie from then on.

What the computer has to do itself goes to `/own`, which the tunnel answers: open a link in the user's browser, save the list of claimed games, switch its
Start at login, change its layout, disconnect it, and show a store's window.

### Whether the server is alive

The icon's part asks for the server's status every 30 s: what its menu says and offers, and its last messages. The menu is the ordinary one, about the server,
with Start at login of the computer and "Disconnect". The server does what is chosen in it. While the server is away, only what the computer can do itself is left.

- **After three questions without an answer** the menu says so, with a "!" beside the gift box. On Windows the icon itself then has a red dot.
- **After a sleep** the last answer may be hours old. Once it is over 2 minutes old the menu says "Connecting to …" instead, and the server is asked at once.
- **After 12 hours of them** there is a notification, once until the server is back. Not sooner, since a laptop that leaves the house each morning would say it each
  morning. Not later, since the shortest giveaways last a day. Only questions count that were asked while the computer had a network, so a night asleep is none.
  It says what the trouble is: something else that answers at the server's address is not a server that is off.
- **A computer that was removed on the server's page** hears of it at once, since that does not pass.
- **An hour in the menu is the server's:** "Next check at 18:00 (server's time)".
- **"Alive" is not "claims".** So the menu always says when the last run was, and a store that signed the user out shows as it does on the server.
- **The server's notifications** come up on the computer as well: a claimed game, a captcha, a sign-in that is over. The server keeps the last 50.

### Claiming nothing

`lootnap claim` itself refuses as long as there is a `server.json`, whoever starts it, and also when that file is damaged. The icon's part then has no schedule either.
A claim that is going on when a computer is connected may finish.

**No claim in the server's place:** a laptop on the road cannot tell a server that is down from one it does not reach. Both would claim the same game, and
two orders close together are what makes Epic ask for a captcha.

"Disconnect" is in the settings, beside the server's address, and does what the same item in the menu does: this computer then claims again. The menu keeps
its item because the settings come from the server: while that is away, the menu is the only way. The sign-ins on this computer are as they were.

## For the owner to review

1. **Notified after 12 hours.** The "!" is there after about two minutes.
2. **A computer cannot add another one.** That takes the page in a browser, with its password.
3. **A container from before this has to be built anew once, for this alone.** Its web server does not know `/computer/`. Lootnap in it still updates itself and
   claims as before; only "Add a computer" says there that a new image is needed (`FILES_FOR_COMPUTERS` in `src/container.rs`).
4. **A reverse proxy with a login of its own** has to let `/computer/` through, or the computer says that something in front of the server asks for a login.
5. **The sign-ins on a connected computer stay where they are.** They are not used, and there again after "Disconnect".

## Tested (Dec 29 2026)

- **On a Mac, without a window:** the page's own process in the role of the container, behind a stand-in for its web server, and a second Lootnap as the
  computer. A link connected it, once. Another certificate, none at all, a used link and an `http` link connected nothing. `lootnap claim` then refused, and
  also when `server.json` was damaged. The icon's part heard the server, and counted the first miss once it was gone.
- **The browser engine of macOS,** without a window: it sends the tunnel's cookie with the page, its scripts, calls, events and web socket. Also when it comes
  from Lootnap's own page, as on connecting, and back and there again. For that the cookie has to be `SameSite=Lax`: with `Strict` it was missing right after
  the redirect, and the window would have stayed empty.

On GitHub, with every pull request:

- **`src/server/acceptance.rs`:** link, certificate, key, tunnel and page together, and that nothing at all goes to a server with another certificate.
- **`container/test.sh`,** in the real image: what is closed without a key, Lootnap itself as the computer, and that a removal ends what is open.
- **`fake-store/cases/page.mjs`, "a computer that is connected",** in the real image, with a screen of its own for the computer: from the link on the page to a
  store's window and a claim in the computer's window, and out again. Its window is the same one from the first to the last step, also as "Wide layout" goes on
  and off.

**At the owner's:** a Mac is connected to the container on their server, two machines. Its window looks as it did before, and when the server claimed a game by itself
(Dec 29 2026), the number of claimed games in it went up by that one.

**Not tried:** the window on Windows; a claim that is started in the computer's window, between two machines; a Windows PC without a network; a reverse proxy; a tailnet's
address; a captcha solved in the computer's window.
