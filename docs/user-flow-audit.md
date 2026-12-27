# The user flow on macOS, Windows and Linux: audit of Dec 23 and 24 2026

Three testers, one per system, used Lootnap as three new users and as somebody in their first week would: the first start, the first
sign-in, closing the window and finding it again, the next morning, and everything that goes wrong. They looked for what is dumb or
annoying. The build was `main` at 5269f5e. What was fixed is in `main` since Dec 24.

## How far to trust it

- **Nobody signed in to a store.** What a signed-in user sees was made by writing its values into a test copy's storage. No claim, no
  captcha and no code was real.
- **macOS: no menu and no notification was seen.** The findings come from the log and the files of a real test copy, from the window's page
  in Chromium, and from the code. The fixed version's window, Epic's sign-in window and Google's popup were looked at once.
- **Windows 11 and Ubuntu 24.04 (in a virtual machine) were used by hand,** with real windows, menus and notifications. Windows had
  Do Not Disturb on, so notifications were seen in the notification centre only.
- Every finding was checked in the code before it was fixed.
- **The fixes and the installers were then tried once more** on the PC and in the virtual machine, which found the points 22 to 30. Their fixes
  were tried a third time, with programs built on Ubuntu for both systems. That round found the points 31 and 32, whose fixes
  were tried by hand on Ubuntu, not on Windows.

## Fixed

Worst first. M is macOS, W Windows, L Linux: where it was found.

### It stopped the user

1. **Starting Lootnap again showed nothing** (W, L). With the window closed that is the usual way back. The running Lootnap now opens its window.
2. **A damaged settings file left a menu with only Quit** (M, W, L), and the advice to open Lootnap again could not help. The menu now has "Start
   over with empty settings", which keeps the old file as `storage.damaged.json`. Opening Lootnap says so each time, and starting over opens the window.

### It misled the user

3. **"Nothing to claim" beside five free games** (M, W, L). A check now says "found 5 free games, claimed none", which games it "saved for a later
   check", or "could not reach Epic Games" when no store answered.
4. **"Sign in" seemed dead during the first look-up** (M, W), just when a new user clicks it. The answer was a notification that macOS had
   not allowed yet. The window now answers its own clicks, at its bottom.
5. **The first window could show "What's new" instead of the sign-in steps** (W, 1 of 26 first starts, the slowest). It was a race between two values
   that the first run stores.
6. **Words for another computer** (W, L): "menu bar", "your Mac". They now fit the system.
7. **Without a network, "Claim now" tried for a minute and a half** (L) and then said "nothing to claim". It now says "This computer is
   offline" at once. Windows still tries first.
8. **A program that was moved while it ran said "os error 2"** (W). It now says "Lootnap was moved. Quit it and open it again."
9. **"Notifications are off" before macOS had asked** (M), and "Notify about new games" could be on without permission. The line now shows only after
   a no, with "Turn on notifications…", and the switch has macOS ask.
10. **The sign-in steps did not fit the stores** (W). Steam wants the account name, GOG and IndieGala have no "Remember me", and GOG and
   Amazon open on a page where Sign in has to be found first. Each store now has its own words.
11. **A sign-in window did not show whose page asks for the password** (W). Its title now starts with the site's address.
12. **Notifications came from "Windows PowerShell"** (W). They now carry Lootnap's name and icon once it is installed: Windows takes both from the entry
    in the Start menu.

### It annoyed the user

13. **The second "Claim now" of a new user took over a minute** (W): it waited for the renewal of a sign-in that never was.
14. **The welcome steps pushed Epic's "Sign in" out of the window** (M). They are shorter and the window is a little taller.
15. **The window never said when the next check is** (M, W), nor how the last one ended. It does now.
16. **A code that only the user can redeem came without a word** (M, W). It gets a notification and the "!", and one name instead of two.
17. **"You're not signed in" came up while the user was signing in** (W).
18. **Google's sign-in popup stayed open after its window was closed** (W).
19. **A click on the gift box only opened the menu** (W). A left click now opens the window and a right click the menu, as with other programs there.
20. **Ubuntu cut notifications before the part that helps** (L): it shows one line. The title now says what it is about ("Sign in to Epic
    Games") and the text starts with what to do.
21. **Links opened behind the browser** (L), so a click seemed to do nothing. The browser now comes to the front.
22. **"Claim now" from the menu ended without a word** (W) when the window was closed or covered. How it ended now comes as a notification.
23. **A second "Sign in" said the window is open, and left it where it was** (W), maybe behind the browser. It now comes to the front.
24. Small things: "just now" for a whole hour, a layout that jumped when claiming was paused, a "Claim unfinished" dialog that said both "next run"
    and "tomorrow", times that did not follow the system's 24 hours, and "signed out: Fortune Seller", as if the game were.

### Found with the installers

25. **A new version installed over a running Lootnap broke it** (L): it opened nothing more, said "Lootnap was moved", and Start at login then
    wrote an entry that starts nothing. Lootnap now sees that and starts the new version by itself.
26. **On GNOME a window behind another one stayed there** (L), after "Open Lootnap", "Claim now" and a click on a notification, 0 of 12. It now
    comes to the front, 9 of 9. GNOME puts it at a new place then, on a small screen with its last lines below the edge.
27. **Google's sign-in popup was 200 pixels high** (L), with its whole address as the title. It now has the size of a window. One that closes
    itself would have left an empty window.
28. **The "!" beside the gift box was missing after a login** (L), 5 of 5: Lootnap set it before Ubuntu's panel had taken in the icon. Now it
    is there, 3 of 3.
29. **Times did not follow GNOME's 24-hour clock** (L).
30. **A first start without a network did not say so** (L). The menu now says "The next check waits for the internet". The window says it only
    after a first check.
31. **Switching "Claim automatically" off and on during a check started a second one** (W) right after it.
32. **"Could not reach" named stores that the user had switched off** (W).
33. **The first start said that Google does not work here.** That was true until Dec 23. Google's page opens now, on all three systems; nobody
    signed in with it for the audit.

## Not fixed

- **The very first check names only Epic when no store can be reached.** The extension's first look-up stops there. Later checks name each.
- **Ubuntu's App Center installs Lootnap and does not list it,** so removing it takes a command, which the README has. A file that describes the
  program did not change that.
- **The gift box was missing twice in about 130 starts on Ubuntu,** with no cause found. Starting Lootnap again opens its window.
- **A screen with less than about 720 pixels of free height cuts off the window's bottom on Ubuntu,** where a program cannot place its window.
- **On Windows a click on a notification in the notification centre does nothing.** Windows tells a running program only of a click on the pop-up,
  which nobody saw, since the PC had Do Not Disturb on. For the centre Lootnap would have to register itself with Windows as the one to start (`ToastActivatorCLSID`).
- **After "Claim now" from the icon's menu on Windows, the window and a notification may both say how it ended,** since the menu keeps the focus.
- **Start at login is off, and only in the menu.** (Changed later on Dec 24 2026: on for new users, and in the window too.) Until then the
  welcome steps ask for it.
- **The extension's part:** a waiting captcha does not name its game in the window (the menu and the notification do), only a store with
  something to claim is known to be signed out, and "Only list free games" and "Claim automatically" can both be on. A GOG giveaway
  that the user claimed on GOG's own site still counts as "found", since the extension does not record it.
- **A store window shows for about two seconds** when the user starts a run and is signed out. A run they start shows its windows on purpose.
- **Google's popup shows its page's title and no address.**
- **Epic's sign-in page asked "Verify you are human" once** on Ubuntu. Nobody tried to pass it, so whether Epic works there is open.
- **Without a tray icon there is no Quit and no Start at login** (GNOME without the AppIndicator extension). The window comes back by starting
  Lootnap again, and the README says how to get the icon.
- **GOG opens its shop, with Google's offer over the Sign in.** The window's title says to choose Sign in. The address is the extension's.
- **"Open store" and "Sign in" list the same stores,** and warnings push the switches down as they come and go.
- **The very first window on a fresh Ubuntu stayed dark for over 6 s.** Later ones took about 3 s.

## What works well

- The first claim comes 30 minutes after the first start by itself, then a check every 6 hours, as the README says.
- Start at login works on Ubuntu after a real restart, and a fresh Ubuntu misses no library.
- Quitting during a run lets it finish. Starting Lootnap twice never makes a second one.
- A damaged settings file is never overwritten.
- The window opens in about 1.5 s, works by keyboard alone, and stays tidy from its smallest size to the full screen.
- The dialogs for a captcha, a page check, an unfinished claim and a checkout that is not free say what happened and what to do.
