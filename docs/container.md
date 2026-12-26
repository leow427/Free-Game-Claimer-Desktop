# FGCD in a container

The files are in `container/`. "Decided" is the owner's word. "For the owner to review" has the questions that came up while it was
built, with the answer it was built with. What FGCD is and how it claims is in [plan.md](plan.md).

## What we want

Somebody with a home server or a NAS starts FGCD with one file and one command, signs in to their stores once in a browser, and
then hears from it only when a store needs them.

**Why:** a server is always on. FGCD on a laptop misses checks while the laptop sleeps, and a giveaway of 24 hours can end
meanwhile. It is also the way people with a server expect to install things.

## Decided

- The full version is the goal, not a trial image alone (the owner, Dec 25 2026).
- It is tested on a home server of the owner's, not on the Mac (the owner, Dec 26 2026).
- It is planned to meet as few captchas as possible, and so that Epic and the other stores most likely work (the owner, Dec 26 2026).
- It is for a server or NAS at home. A rented server is at the user's own risk: it may work, but we neither test nor promise it
  (the owner, Dec 25 2026). Why: at home the stores see the connection the user always has, and the page with the sign-ins stays inside the
  home network. A rented server has neither. The README has to say so, and has to warn against opening the page to the internet.

## How it is built (Dec 26 2026)

FGCD's own code stays as it is, as far as we know now. Everything new is in a folder `container/`.

| Question | Choice | Why |
|---|---|---|
| Form | One Docker image for Intel/AMD and ARM, and one compose file | Works in Docker, Podman, Portainer, Unraid, Synology and TrueNAS |
| Base | `jlesage/baseimage-gui`, Ubuntu 24.04, a fixed version | About 100 MB. FGCD is tested on Ubuntu 24.04 already, and it gets the browser engine's fixes. LinuxServer's Selkies base does the same but is built for whole desktops, with `sudo` without a password: too much beside store sign-ins |
| FGCD in it | Built from this repository, not from the `.deb` | FGCD's own updates are off by that |
| Login | No start without a password. HTTPS only, reachable in the home network. The base's second way in, VNC without a password, is off | A server is used from another computer |
| Data | One folder, `/config` | An update keeps the sign-ins |
| Messages | A small notification program (dunst) passes FGCD's notifications to [Apprise](https://github.com/caronc/apprise), if the user gives it an address | No change in FGCD, and ntfy, Discord, Telegram, Gotify and email work with one setting |
| Scheduled runs | Windows stay hidden, as on a computer | Looked at again only if Epic stalls |
| Closed windows | A bar at the bottom has a button for each window and the gift box, whose menu opens FGCD's window again | As on a computer, and FGCD's texts about the gift box stay true. It also finds a window that another one covers |
| Links | A small window shows the address and copies it | There is no browser in the container |
| Stopping | A claim that is going on gets up to a minute | It takes about 12 s |
| If Epic refuses | The container still comes, for the other stores, and the README says so | Steam, GOG, Prime Gaming and IndieGala are worth it |

## Few captchas, and stores that work

What makes a store ask, as far as FGCD's own log and other projects show, and what the container does about it. Nothing here disguises
anything (AGENTS.md): it is an ordinary browser engine on an ordinary desktop, used from the user's own home.

| What helps | How |
|---|---|
| Epic checkouts far apart: 8 of 11 within 3 hours of another met a captcha, 0 of 2 later ones | FGCD's scheduled runs do that already. The README advises against Claim now for several Epic games |
| The connection the user always has | For servers at home. No VPN, no rented server. IndieGala seems to sign out a visit from another address, and here signing in and claiming use the same one |
| The same returning visitor | The sign-ins and the browser's data are in `/config` and outlive updates |
| One FGCD for each account | The README says to turn a store off in the other one, or both claim the same game at once |
| A browser engine that lacks nothing | English as its language, which FGCD is tested with; the base has none. Graphics (computed, or by the server's card with `/dev/dri`), video, fonts and emoji are installed. A bare image leaves them out, and a check that draws something then fails or loops |
| A new browser engine | Ubuntu 24.04 gets WebKitGTK's newest versions. An image has to be built anew for them |
| The user's true time zone | `TZ`. A container is in UTC unless told otherwise |
| Somebody to solve the captcha that comes all the same | A message to the phone, then the page |

## The idea in one picture

```
your browser  --->  web page with a login  --->  virtual desktop  --->  FGCD  --->  the stores
                    \_________________________ the container ______________________/
                                                     |
                                       a folder on the server:
                                       settings, log and sign-ins
```

A container is a box with a program and everything it needs, which runs the same on any server. FGCD needs a desktop with
windows, and a server has none. So the box brings a small desktop of its own. Nobody sees it on a screen: the container shows it
as a web page.

## The parts, and why each is there

### 1. A virtual desktop

**What:** a screen that exists in memory only, and a small program that manages windows on it.

**Why:** FGCD claims by opening the real store page in a real browser window. Epic answered Chromium started without any window
with an error (plan.md, "What decides the design"), and on Linux FGCD's browser engine does not start without a screen at all. In a
scheduled run that window exists but is not shown. This is no trick to hide something: the window is real, only its screen is not.

**What we know:** GitHub's Linux machines run FGCD like this against the fake store on every pull request. Measured over three
rounds, all 147 cases passed.

### 2. A web page that shows that desktop

**What:** the desktop as a picture in the browser, with mouse and keyboard.

**Why:** two things need a person, signing in and solving a captcha. Both belong to the browser inside FGCD, so they cannot be
done in another browser. The same page also shows FGCD's window, so we need no second set of settings pages.

**Instead of that:** a web page of FGCD's own for the settings. It would look better on a phone, but the sign-in would still need
the picture of the desktop, so it comes on top and saves nothing.

### 3. A ready-made base

**What:** the image [jlesage/baseimage-gui](https://github.com/jlesage/docker-baseimage-gui) brings parts 1 and 2, a login, HTTPS and
the handling of file permissions. It exists for Intel/AMD and ARM and has the MIT license.

**Why:** it does what we would otherwise build from five programs and keep up to date ourselves.

**The price:** we depend on somebody else's project. If it ends, we build those parts ourselves.

**Added to it:** a bar at the bottom (tint2), where the gift box and its menu show as on any Linux desktop, and two rules for its window
manager. FGCD's window stands at the right, so a sign-in or a captcha opens beside it. Without them the sign-in window came up behind it.

### 4. A login that cannot be left out

**What:** the container refuses to start without a password, without HTTPS, with VNC switched on, and with a word for these switches that
the base does not know, since it takes such a word as no. Only the login that is set now counts, not an earlier one.

**Why:** FGCD had no door to the network until now. Whoever opens this page is signed in to the user's stores, Amazon included. The base has no
login unless one is set, so we have to insist on it.

**The price:** one more step for the user, and a browser warning, since a home server has no official certificate.

### 5. One folder for everything worth keeping

**What:** settings, the log and the sign-ins are kept in one folder outside the container.

**Why:** a container is thrown away at each update. Without the folder every update would sign the user out. On Linux FGCD keeps
all of it in one place already.

**To know:** that folder is as good as being signed in, so it does not belong in a shared backup. Other users of the server cannot read
the sign-ins in it (`UMASK`). What the user saves in FGCD's window, the list of claimed games, is in its `Downloads`.

### 6. Messages to the phone

**What:** when a captcha waits or a store has signed the user out, a message goes to a service of the user's choice, such as
[ntfy](https://ntfy.sh) or Discord. Off until the user sets it up.

**Why:** FGCD's notifications appear on its desktop, which nobody looks at here. Without this a sign-out goes unnoticed and
FGCD claims nothing for weeks.

**Two ways:** a small helper in the container passes FGCD's notifications on, and FGCD stays as it is. Or FGCD sends them itself, which
is more reliable and also works outside a container, but is new code that sends something out of the app. The README promises
that FGCD sends nothing by itself, so that text would have to change.

### 7. Updates by a new image

**What:** FGCD's own updates are off in the container. The user pulls a new image instead.

**Why:** to update itself FGCD ends and starts the new version. In a container the end of the program is the end of the
container. An image is also expected to be the version it says.

**How:** FGCD updates itself only as a `.deb`. Built without one, it does not try.

### 8. A stop that waits

**What:** when the container is told to stop, a claim that is going on gets time to finish.

**Why:** Docker stops everything after 10 seconds, the base after 5. That can hit the middle of a checkout. The fake store showed
that the next run copes with it and orders nothing twice, so this is about losing no time, not about safety.

**How:** the base tells every process to end a quarter of a second after the first, the desktop too, and no setting changes that. But it
waits for a service's own `kill` program before (`services.d/app/kill`), so the wait is there. `SERVICES_GRACETIME` comes too late.

## The big question: Epic

FGCD has never claimed on Epic on Linux, in a container or not. Its real claim on Linux was a free add-on on Steam.

- Epic's sign-in page asked "Verify you are human" once of two times on Ubuntu, and the one time it was opened in the container
  (Dec 26 2026, from a home connection). Nobody tried to pass it.
- [free-games-claimer](https://github.com/vogler/free-games-claimer), a similar project, advises against its own Docker image for Epic because
  of captchas. It uses another browser engine, so this says little about FGCD.
- [One report](https://www.gigazine.net/gsc_news/en/20260601-cloudflare-turnstile) says that Cloudflare's check goes round in circles in browsers
  with FGCD's Linux engine. The one it names hides its graphics details, which FGCD does not.

Reading more does not answer this. A sign-in by hand and a dry run do, and a dry run stops before the order.

**If Epic refuses:** the rule in AGENTS.md stays, no work-around for a bot check. Then the container is for Steam, GOG, IndieGala and Prime
Gaming, and the README says so.

## For the owner to review

Questions that came up while building, each with the answer it was built with. All of them can still be changed.

1. **Can the login or HTTPS be switched off?** No, and the password needs at least 8 characters. Somebody with a reverse proxy of
   their own may ask for it. They can still put the proxy in front of the HTTPS page.
2. **Which messages service?** All that Apprise knows, with one setting. That adds Python to the image.
3. **What does a link do, without a browser?** A small window shows its address and copies it.
4. **What does Quit do?** FGCD starts again, since a server's FGCD is meant to run. `docker compose stop` ends it.
5. **Start at login** is still in FGCD's window and does nothing in a container. Hiding it needs a change in FGCD itself.
6. **Do scheduled runs show their windows?** No, they stay hidden, as on a computer.
7. **What if Epic refuses the container?** It still comes, for the other stores, and the README says so.
8. **May FGCD run on a computer and a server for the same account?** The README advises against it.
9. **Where does the image come from?** For now the compose file builds it on the user's server from the source. A finished image on
   GitHub's registry, built anew every week for the browser engine's fixes, is a release and waits for the owner's word. It would help:
   a server with a hard disk needs more than half an hour for the build, and downloads about 400 MB of tools for it.

10. **Which language?** English only, the one FGCD is tested with. Store pages in other languages are open for FGCD as a whole.
11. **Where do the windows open?** FGCD's own at the right and always below the others, so that a sign-in or a captcha is never covered.
12. **Who may read the data folder?** Only the user the container runs as. A backup program of another user needs `UMASK` changed.

## What is left

1. Epic: the owner signs in by hand, then a dry run. The result goes into plan.md, whatever it is.
2. Publishing the image, with the owner's word.
