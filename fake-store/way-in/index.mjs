// How a test copy of Lootnap reaches the fake store and trusts it, and how the test user (user.mjs) gets into it. All of it
// comes from outside and holds for the test's own processes only: no certificate is installed and no setting is changed.
//
// Each system's file has:
//   prepare(work)         once, before the first case, such as compiling a library into `work`
//   environment({ work, dir, name, port, userPort })   for each process of the copy: the fake store is at 127.0.0.1:<port>, the
//                         test user listens at 127.0.0.1:<userPort>, and `dir` is the data folder of the copy with that `name`
//   isLoaded(complaints)  whether the process, going by its standard error, really took the way in
//   picture(path, display)   once done, a picture of the whole screen as a PNG. `display`: which one, on Linux
//   isOwnHost(host)       optional: whether the webview itself asks that host for something, whatever page is open
//   forget(name)          what the system kept under the copy's name, deleted
//   leave()               at the very end, where something of its own still runs

import { linux } from "./linux.mjs";
import { mac } from "./mac.mjs";
import { windows } from "./windows.mjs";

export const wayIn = { darwin: mac, linux, win32: windows }[process.platform];
