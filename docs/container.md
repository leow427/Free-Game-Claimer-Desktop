# FGCD in a container (draft)

**A draft to talk about, written Dec 25 2026.** Nothing here is built or tested, and nothing is decided except what "Decided"
says. A decision moves there with its reason. What FGCD is and how it claims is in [plan.md](plan.md).

## What we want

Somebody with a home server or a NAS starts FGCD with one file and one command, signs in to their stores once in a browser, and
then hears from it only when a store needs them.

**Why:** a server is always on. FGCD on a laptop misses checks while the laptop sleeps, and a giveaway of 24 hours can end
meanwhile. It is also the way people with a server expect to install things.

## Decided

- The full version is the goal, not a trial image alone (the owner, Dec 25 2026).
- It is tested on the owner's Mac first (the owner, Dec 25 2026).
- What we do and why is understood and agreed on before anything is installed or built (the owner, Dec 25 2026).
- It is for a server or NAS at home. A rented server is at the user's own risk: it may work, but we neither test nor promise it
  (the owner, Dec 25 2026). Why: at home the stores see the connection the user always has, and the page with the sign-ins stays inside the
  home network. A rented server has neither. The README has to say so, and has to warn against opening the page to the internet.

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

**Not known:** whether the gift box and its menu show up on that desktop. If not, a small panel has to be added.

### 4. A login that cannot be left out

**What:** the container refuses to start without a password, uses HTTPS, and at first answers only on the computer it runs on.

**Why:** FGCD had no door to the network until now. Whoever opens this page is signed in to the user's stores, Amazon included. The base has no
login unless one is set, so we have to insist on it.

**The price:** one more step for the user, and a browser warning, since a home server has no official certificate.

### 5. One folder for everything worth keeping

**What:** settings, the log and the sign-ins are kept in one folder outside the container.

**Why:** a container is thrown away at each update. Without the folder every update would sign the user out. On Linux FGCD keeps
all of it in one place already.

**To know:** that folder is as good as being signed in, so it does not belong in a shared backup.

### 6. Messages to the phone

**What:** when a captcha waits or a store has signed the user out, a message goes to a service of the user's choice, at first
[ntfy](https://ntfy.sh). Off until the user sets it up.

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

## The big question: Epic

FGCD has never claimed on Epic on Linux, in a container or not. Its real claim on Linux was a free add-on on Steam.

- Epic's sign-in page asked "Verify you are human" once of two times on Ubuntu. Nobody tried to pass it.
- [free-games-claimer](https://github.com/vogler/free-games-claimer), a similar project, advises against its own Docker image for Epic because
  of captchas. It uses another browser engine, so this says little about FGCD.
- [One report](https://www.gigazine.net/gsc_news/en/20260601-cloudflare-turnstile) says that Cloudflare's check goes round in circles in browsers
  with FGCD's Linux engine. The one it names hides its graphics details, which FGCD does not.

Reading more does not answer this. A sign-in by hand and a dry run do, and a dry run stops before the order. Hence Epic is
tried as soon as the container starts at all, before the parts 4 to 8.

**If Epic refuses:** the rule in AGENTS.md stays, no work-around for a bot check. Then the container is for Steam, GOG, IndieGala and Prime
Gaming, or we drop it.

## The order

1. A container app on the Mac. Containers are Linux, so a Mac needs a small Linux machine in the background. Colima does that without a window.
2. FGCD starts in the container and its window shows in the browser (parts 1 to 3 and 5).
3. Epic: a sign-in by hand and a dry run. Then we talk again.
4. The rest: the login, the messages, updates, stopping (parts 4 and 6 to 8).
5. Tests: the fake store in the container on GitHub, for Intel/AMD and ARM. On the Mac restarts, sign-ins that last and a scheduled run.
6. A file to copy, a section in the README, and what was decided and tested in plan.md.
7. Publishing the image. That is a release, so the owner is asked first.

**What the Mac cannot show:** it tests the ARM image, while most servers need the one for Intel/AMD. It also uses a home connection, so
it says nothing about rented servers, which stores may trust less.

## To talk about

1. **If Epic refuses, is it still worth it?**
2. **Is a picture of a desktop in the browser good enough to use?** It is little work, but clumsy on a phone.
3. **How strict is the login?** Suggested: no start without a password. Part 4 also says that the page answers only on the computer it
   runs on at first. A home server is mostly used from another computer, so that may have to become the home network.
4. **Who sends the messages, a helper or FGCD itself?** And is ntfy enough at first?
5. **Are the windows of a scheduled run shown on the virtual desktop?** On a computer they are not, so that they disturb nobody, and a
   hidden page is slowed (measured on macOS only). In a container they would disturb nobody. But a page would then say "visible" while nobody
   looks, which plan.md calls close to a work-around for bot checks. Suggested: hidden as everywhere, unless the try on Epic stalls.
