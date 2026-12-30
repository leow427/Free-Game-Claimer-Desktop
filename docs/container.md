# Lootnap in a container

The files are in `container/`. "Decided" is the owner's word. "For the owner to review" has the questions that came up while it was
built, with the answer it was built with. What Lootnap is and how it claims is in [plan.md](plan.md).

## What we want

Somebody with a home server or a NAS starts Lootnap with one file and one command, signs in to their stores once in a browser, and
then hears from it only when a store needs them.

**Why:** a server is always on. Lootnap on a laptop misses checks while the laptop sleeps, and a giveaway of 24 hours can end
meanwhile. It is also the way people with a server expect to install things.

## Decided

- The full version is the goal, not a trial image alone (the owner, Dec 25 2026).
- It is tested on a home server of the owner's, not on the Mac (the owner, Dec 26 2026).
- It is planned to meet as few captchas as possible, and so that Epic and the other stores most likely work (the owner, Dec 26 2026).
- It is for a server or NAS at home. A rented server is at the user's own risk: it may work, but we neither test nor promise it
  (the owner, Dec 25 2026). Why: at home the stores see the connection the user always has, and the page with the sign-ins stays inside the
  home network. A rented server has neither. The README has to say so, and has to warn against opening the page to the internet.

## How it is built (Dec 26 2026)

Everything around Lootnap is in a folder `container/`. In Lootnap itself only its window differs there: it is a web page (part 2).

| Question | Choice | Why |
|---|---|---|
| Form | One Docker image for Intel/AMD and ARM, and one compose file | Works in Docker, Podman, Portainer, Unraid, Synology and TrueNAS |
| Base | `jlesage/baseimage-gui`, Ubuntu 24.04, a fixed version | About 100 MB. Lootnap is tested on Ubuntu 24.04 already, and it gets the browser engine's fixes. LinuxServer's Selkies base does the same but is built for whole desktops, with `sudo` without a password: too much beside store sign-ins |
| Lootnap in it | Built from this repository, not from the `.deb` | The image is what its source says. Newer versions come as updates |
| Updates | Lootnap updates itself, as on a computer (part 7) | It works with every kind of server, and nothing gets to control Docker for it |
| Login | No start without a password. HTTPS only, reachable in the home network. The base's second way in, VNC without a password, is off | A server is used from another computer |
| Data | One folder, `/config` | An update keeps the sign-ins |
| Messages | A small notification program (dunst) passes Lootnap's notifications to [Apprise](https://github.com/caronc/apprise), if the user gives it an address | No change in Lootnap, and ntfy, Discord, Telegram, Gotify and email work with one setting |
| Scheduled runs | Windows stay hidden, as on a computer | Looked at again only if Epic stalls |
| Lootnap's window | A real web page, the same one as on a computer. What the gift box's menu has is on it: how Lootnap is doing, what waits, the stores | Sharp text, and it fits a phone. The owner asked for it after using the picture of a desktop (Dec 26 2026) |
| A store's window | Slides into that page when it needs the user, and out when it is done | The one thing that has to be a picture |
| Links | Open in the user's own browser | They look at the page with one |
| Stopping | A claim that is going on gets up to a minute | It takes about 12 s |
| If Epic refuses | The container still comes, for the other stores, and the README says so | Steam, GOG, Prime Gaming and IndieGala are worth it |

## Few captchas, and stores that work

What makes a store ask, as far as Lootnap's own log and other projects show, and what the container does about it. Nothing here disguises
anything (AGENTS.md): it is an ordinary browser engine on an ordinary desktop, used from the user's own home.

| What helps | How |
|---|---|
| Epic checkouts far apart: 8 of 11 within 3 hours of another met a captcha, 0 of 2 later ones | Lootnap's scheduled runs do that already. The README advises against Claim now for several Epic games |
| The connection the user always has | For servers at home. No VPN, no rented server. IndieGala seems to sign out a visit from another address, and here signing in and claiming use the same one |
| The same returning visitor | The sign-ins and the browser's data are in `/config` and outlive updates |
| One Lootnap for each account | The README says to turn a store off in the other one, or both claim the same game at once |
| A browser engine that lacks nothing | English as its language, which Lootnap is tested with; the base has none. Graphics (computed, or by the server's card with `/dev/dri`), video, fonts and emoji are installed. A bare image leaves them out, and a check that draws something then fails or loops |
| A new browser engine | Ubuntu 24.04 gets WebKitGTK's newest versions. An image has to be built anew for them |
| The user's true time zone | `TZ`. A container is in UTC unless told otherwise. "Every day at" goes by it too |
| Somebody to solve the captcha that comes all the same | A message to the phone, then the page |

## The idea in one picture

```
your browser  --->  the login  --->  Lootnap's page  --->  Lootnap  --->  a store's window  --->  the store
                                          |                              on a virtual desktop
                                          +--- a picture of it, when it needs you ---+
                    \___________________________ the container ___________________________/
                                                       |
                                         a folder on the server:
                                         settings, log and sign-ins
```

A container is a box with a program and everything it needs, which runs the same on any server. Lootnap needs a desktop with
windows, and a server has none. So the box brings a small desktop of its own, which nobody sees on a screen.

## The parts, and why each is there

### 1. A virtual desktop

**What:** a screen that exists in memory only, and a small program that manages windows on it.

**Why:** Lootnap claims by opening the real store page in a real browser window. Epic answered Chromium started without any window
with an error (plan.md, "What decides the design"), and on Linux Lootnap's browser engine does not start without a screen at all. In a
scheduled run that window exists but is not shown. This is no trick to hide something: the window is real, only its screen is not.

**What we know:** GitHub's Linux machines run Lootnap like this against the fake store on every pull request. Measured over three
rounds, all 147 cases passed.

### 2. Lootnap's page, and a store's window in it

**What:** Lootnap's window is a web page there. When a store wants something from the user, that store's window slides into it, as a picture with
mouse and keyboard, and out again when it is done.

**Why:** two things need a person, signing in and solving a captcha. Both belong to the browser inside Lootnap, so they cannot be done in
another one, and a picture of its window is the only way. Everything else needs no picture. The first version showed the whole desktop, Lootnap's
window too: blurred on some screens, and hardly to be used on a phone.

**How:** `lootnap window` opens no window in the container and serves the same page, to the container's web server only (`src/web.rs`). Both the
page and the picture are behind the login. The server tells an open page what is new. A page nobody looks at is told nothing.

- **When the panel opens:** a window at work has a title that starts with Lootnap's name, and stays out of the way. One that needs the user, for
  a sign-in or a captcha, says so in its title. "Hide" puts it away without closing it.
- **Which site it is:** the panel's header says it, since there is no address bar. Lootnap puts it there, not the page in the window.
- **Pasting** goes from the user's own clipboard to the window. A phone gets a button for its keyboard.
- **Another website** can lead to the page and do nothing more with the user's login (`container/rootfs/etc/lootnap/page.conf`). A reverse proxy
  has to pass the browser's `Host` on, or no store's window comes up.
- **When the server is gone,** the page says so: after 20 s without a word from it, and within about three seconds once the page is looked at again or the
  computer wakes up. The server says something every second, since a connection whose other end hangs or is in another network looks open for
  minutes (`page/web-live.ts`). The page goes on trying by itself. The window of a connected computer does the same.
- **Whose clock:** the hour of "Every day at" is one of the server's clock (`TZ`). Where the reader's clock shows another time then, the page says both, and
  its time of the next check is the reader's (`page/server-time.ts`).
- **If the page is ever wrong,** the whole desktop is still at `/index.html`.

### 3. A ready-made base

**What:** the image [jlesage/baseimage-gui](https://github.com/jlesage/docker-baseimage-gui) brings parts 1 and 2, a login, HTTPS and
the handling of file permissions. It exists for Intel/AMD and ARM and has the MIT license.

**Why:** it does what we would otherwise build from five programs and keep up to date ourselves.

**The price:** we depend on somebody else's project. If it ends, we build those parts ourselves.

**Changed in it:** Lootnap's page and a login page of our own in place of its own, and one rule for its window manager. The base lets every window fill
the desktop. A window at work keeps the size it has on a computer, since a store lays its page out for that.

### 4. A login that cannot be left out

**What:** the container refuses to start without a password, without HTTPS, with VNC switched on, and with a word for these switches that
the base does not know, since it takes such a word as no. Only the login that is set now counts, not an earlier one.

**Why:** Lootnap had no door to the network until now. Whoever opens this page is signed in to the user's stores, Amazon included. The base has no
login unless one is set, so we have to insist on it.

**The price:** one more step for the user, and a browser warning, since a home server has no official certificate.

### 5. One folder for everything worth keeping

**What:** settings, the log and the sign-ins are kept in one folder outside the container.

**Why:** a container is thrown away whenever its image changes. Without the folder that would sign the user out. On Linux Lootnap keeps
all of it in one place already.

**To know:** that folder is as good as being signed in, so it does not belong in a shared backup. Other users of the server cannot look
into it.

### 6. Messages to the phone

**What:** when a captcha waits or a store has signed the user out, a message goes to a service of the user's choice, such as
[ntfy](https://ntfy.sh) or Discord. Off until the user sets it up.

**Why:** nobody looks at Lootnap's page all day. Without this a sign-out goes unnoticed and
Lootnap claims nothing for weeks.

**Without an address** only connected computers (part 9) show what Lootnap has to say. The page's settings say so below "Notify about new games", until
`LOOTNAP_NOTIFY_URLS` is set.

**Two ways:** a small helper in the container passes Lootnap's notifications on, and Lootnap stays as it is. Or Lootnap sends them itself, which
is more reliable and also works outside a container, but is new code that sends something out of the app. The README promises
that Lootnap sends nothing by itself, so that text would have to change.

### 7. Lootnap updates itself

**What:** once a day Lootnap looks for a new release, as on a computer, and goes on as that ([releasing.md](releasing.md)). Until Dec 29 2026 this
was off, and the user had to build a new image for each version.

**How:** the image stays as it is. The release's `.deb` is checked against the update key and unpacked into the data folder, under
`versions/`. Lootnap then ends, the container starts it again, and the image's Lootnap hands over to the newest one there. A new container of an old
image does the same. An image that is built anew later and has the same version or a newer one uses its own.

**Why not a new image by itself,** as Watchtower and others do: there is no finished image to pull yet
([below](#for-the-owner-to-review)), and a program that exchanges containers needs control over Docker, which is as good as being root on
the server. Lootnap's own way needs neither, and takes only what is signed.

**The page meanwhile** says that Lootnap is starting, and loads itself anew. Lootnap does not wait until nobody looks at the page, since one that is
left open would keep it from ever updating. A claim or a store's window that is open does make it wait.

**What does not update itself** is the rest of the image: the browser engine, the web server and the desktop. The browser engine gets security
fixes, so the README asks for a new image every month or two.

**When a new Lootnap needs a newer image,** as after a change to `container/rootfs/etc/lootnap/page.conf` that its page cannot do without, raise the
number in `src/container.rs` (`FILES`) and in the `Dockerfile` (`LOOTNAP_CONTAINER`). An older image then keeps the Lootnap it has, and
sends a message once a day that it has to be built anew.

**If a new version ends right after its start,** the container starts it over and over: the page goes on saying that Lootnap is starting, and no
message comes, since nothing is left that could send one. A version that cannot even say its number is not put in place, so this takes one that
breaks later. A new image helps once a repaired version is out. Until then, go back:

**To go back to the image's own version,** stop the container and delete `versions` in `data/xdg/data/io.github.leow427.lootnap`. The next look
brings the newest release again.

**When only one thing needs a newer image,** that thing asks for it and the updates go on. So it is with connecting a computer
(`FILES_FOR_COMPUTERS`, [server.md](server.md)).

### 8. A stop that waits

**What:** when the container is told to stop, a claim that is going on gets time to finish.

**Why:** Docker stops everything after 10 seconds, the base after 5. That can hit the middle of a checkout. The fake store showed
that the next run copes with it and orders nothing twice, so this is about losing no time, not about safety.

**How:** the base tells every process to end a quarter of a second after the first, the desktop too, and no setting changes that. But it
waits for a service's own `kill` program before (`services.d/app/kill`), so the wait is there. `SERVICES_GRACETIME` comes too late.

### 9. Lootnap on other computers

**What:** Lootnap on a Mac or a PC can be connected to the one in the container. It then shows and controls that one, and claims nothing itself.
All about it is in [server.md](server.md).

**Why here too:** it is a second way in, `/computer/`, beside the login. A key opens it, which each computer gets for a link from the page.

## The big question: Epic

**It claims there.** On Dec 29 2026 the container on the owner's server claimed its first real game, at Epic, in a scheduled run: 14 s, no captcha, no window
([plan.md](plan.md#the-first-claim-in-the-container-dec-29-2026)). It was also Lootnap's first on Epic under Linux. One claim is no proof that captchas stay
rare there. A Prime Gaming game with a code for GOG followed the same night. What was known before:

- Epic's sign-in page asked "Verify you are human" once of two times on Ubuntu, and the one time it was opened in the container
  (Dec 26 2026, from a home connection). Nobody tried to pass it.
- [free-games-claimer](https://github.com/vogler/free-games-claimer), a similar project, advises against its own Docker image for Epic because
  of captchas. It uses another browser engine, so this says little about Lootnap.
- [One report](https://www.gigazine.net/gsc_news/en/20260601-cloudflare-turnstile) says that Cloudflare's check goes round in circles in browsers
  with Lootnap's Linux engine. The one it names hides its graphics details, which Lootnap does not.

- On Dec 27 2026 the owner signed in to Epic in the container, with Google and at the second try. A dry run found them signed in and met no captcha.

**If Epic refuses one day:** the rule in AGENTS.md stays, no work-around for a bot check. Then the container is for Steam, GOG, IndieGala and Prime
Gaming, and the README says so.

## For the owner to review

Questions that came up while building, each with the answer it was built with. All of them can still be changed.

1. **Can the login or HTTPS be switched off?** No, and the password needs at least 8 characters. Somebody with a reverse proxy of
   their own may ask for it. They can still put the proxy in front of the HTTPS page.
2. **Which messages service?** All that Apprise knows, with one setting. That adds Python to the image.
3. ~~**What does a link do, without a browser?**~~ It opens in the user's own.
4. ~~**What does Quit do?**~~ The page has none. `docker compose stop` ends Lootnap.
5. ~~**Start at login** does nothing in a container.~~ It is gone there, in the window and in the menu (the owner, Dec 26 2026).
6. **Do scheduled runs show their windows?** No, they stay hidden, as on a computer.
7. **What if Epic refuses the container?** It still comes, for the other stores, and the README says so.
8. **May Lootnap run on a computer and a server for the same account?** The README advises against it. A computer that is
   [connected](server.md) to the server claims nothing, so that is the way to have both.
9. **Where does the image come from?** For now the compose file builds it on the user's server from the source. A finished image on
   GitHub's registry, built anew every week for the browser engine's fixes, is a release and waits for the owner's word. Since Dec 29 2026 it is no
   longer needed for new versions of Lootnap, only for the rest of the image. It would help:
   a server with a hard disk needs more than half an hour for the build, and downloads about 400 MB of tools for it.

10. **Which language?** English only, the one Lootnap is tested with. Store pages in other languages are open for Lootnap as a whole.
11. ~~**Where do the windows open?**~~ Lootnap's is the page, and a store's slides into it.
12. **Who may read the data folder?** Only the user the container runs as, and root. The container sees to that at each start.

## What is left

1. Publishing the image, with the owner's word.
2. The first update from a real release. Containers from before Dec 30 2026 have to be built anew once for it, the owner's too.
