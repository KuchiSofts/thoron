// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks' docstrings, word for word: the help of each command (its command line names this program when
//! it is shown).

/// tools/qa/adblock_syntax_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-syntax-check`
pub const SYNTAX_DOC: &str = r#"Native ad blocking, the rest of the filter syntax, checked end to end and offline (ROADMAP P5.22):
procedural hide rules (`:shadow()` among them), `$removeparam`, `$csp`, `$permissions` and `method=`.

The check uses the browser's own bundled lists. For each kind of rule it takes the first real rule that is
simple enough to build a page for, serves that page under the rule's site name from a local server
(host-resolver rules send the names to 127.0.0.1 and make every other name fail), and loads it on throwaway
profiles:

    has-text       an element with the rule's text is hidden, one without it is not
    upward         the ancestor the rule climbs to is hidden, the one above it is not
    remove         the element is taken out of the page
    remove-class   the class is taken off the element
    remove-attr    the attribute is taken off the element
    style          the element gets the rule's style
    removeparam    the parameter is gone from a page's address (the server and the page both see the clean
                   address), from a frame's and from a fetch; an image request keeps it
    csp            the page is under the rule's policy: what it forbids is refused and reported
    permissions    every browser feature the lists switch off for all sites is off for the page, also
                   when the site's own header keeps it
    permissions-kept   on a site with an exception for one of them, that one stays and the others are off
    method         a rule for requests sent with POST stops such a request and lets one with GET through
    shadow         a widget whose shadow tree holds what the rule looks for is marked by the procedural runner,
                   whether the tree is open or closed; one without it is not (judged by the runner's mark, as
                   other rules of the lists hide such widgets by their class anyway)

in four modes:

    control    native blocking off: nothing is touched
    native     native blocking on: every rule has acted
    frame      the pages inside frames of a page on 127.0.0.1: the rules apply in a frame too (not the
               permissions rules: they leave pages on the PC itself alone, and what is in them)
    site-off   ads allowed on each site (the per-site switch): nothing is touched

Besides the list rules, the page-side runner for procedural rules (procedural.js) is run on a fixture page
with a battery of hand-written rules, one per operator, and looked at again after the page changes.

    py -3 -I tools/qa/adblock_syntax_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode and the runner battery pass.
"#;

/// tools/qa/adblock_cosmetic_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-cosmetic-check`
pub const COSMETIC_DOC: &str = r#"Native ad blocking, scriptlets and hide rules, checked end to end and offline (ROADMAP P5.20).

The check uses the browser's own bundled lists. It looks in them for a site that has both a simple
scriptlet rule (`site##+js(set, name, true)`) and a simple hide rule (`site##.class` or `site###id`),
serves a small page under that site's name from a local server (host-resolver rules send the name to
127.0.0.1 and make every other name fail), and loads it on throwaway profiles:

    control    native blocking off: the property is not set, the elements show
    native     native blocking on: the scriptlet ran before the page's first script (the property has
               the rule's value) and the site's element is hidden; so are two elements with class names
               from generic rules (`##.name`), one there from the start and one the page adds a second
               after it has loaded
    frame      the same page inside a frame of a page on 127.0.0.1: all of it applies in the frame too
    site-off   ads allowed on that site (the per-site switch): nothing is touched

    py -3 -I tools/qa/adblock_cosmetic_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

/// tools/qa/adblock_redirect_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-redirect-check`
pub const REDIRECT_DOC: &str = r#"Native ad blocking, redirects, checked end to end and offline (ROADMAP P5.25).

A request the lists allow can be redirected by its server to something they block, or to an address with a
tracking parameter. The native blocker looks at every redirect again. This check serves a page from a local
server (host-resolver rules send two names to 127.0.0.1 and make every other name fail) whose requests all
go through a redirect first:

    to the ad host      a script, an image, a fetch, a frame, and a script through two redirects: none may
                        reach the ad host, and the script must not run
    to a parameter      a fetch and a frame redirected to an address with a parameter the lists take out
                        (`$removeparam`): the server is asked for the clean address
    harmless            a script and an image redirected within the site: both must still load, in every mode

and opens two more addresses in tabs of their own:

    landing             a redirect to a page address with the parameter: the server is asked for the clean
                        address, and the page itself sees the clean address
    insist              a site that answers the clean address by sending the browser back to the one with
                        the parameter: the page must still load (the browser gives way after one try)

in three modes: control (native blocking off: every redirect is followed as it is), native, and site-off
(ads allowed on the site: as control).

    py -3 -I tools/qa/adblock_redirect_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

/// tools/qa/adblock_worker_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-worker-check`
pub const WORKER_DOC: &str = r#"Native ad blocking, the scripts workers start from, prefetches and WebSockets, checked offline
(ROADMAP P5.27, P5.29).

Some requests are not made by a page's document the usual way: the script a worker or a shared worker is
started from, the scripts a service worker is started from and imports (it may import them from another
site, which is how push-advertising networks get onto a site), what a page asks the browser to fetch
ahead of time (`<link rel="prefetch">`), and WebSocket connections, which are not requests for a file at
all. This check serves a page from a local server on 127.0.0.1 (a service worker needs a trustworthy
address; host-resolver rules send the ad host there too and make every other name fail) that starts each
of them:

    a worker and a shared worker whose script has a path the lists block on every site (the first plain
        rule of that kind in the bundled lists): neither script is fetched, and neither worker starts
    a service worker of the site whose script imports one from an ad host: the import is not fetched,
        and the service worker is still registered
    a prefetch of a script on the ad host: not fetched
    a WebSocket to the ad host: not opened, and the server never hears of it
    a WebSocket to the site itself: opens, in every mode (the server answers the handshake)
    a plain worker, and a module worker that imports another file: both start, in every mode

in three modes: control (native blocking off: everything is fetched and runs), native, and site-off (ads
allowed on the site: as control).

    py -3 -I tools/qa/adblock_worker_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

/// tools/qa/adblock_earlyhints_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-earlyhints-check`
pub const EARLYHINTS_DOC: &str = r#"Native ad blocking, preloads announced by "103 Early Hints", checked end to end and offline (ROADMAP P5.28).

While a server works on a page, it may send "103 Early Hints" with `Link: <...>; rel=preload` headers, and
the browser fetches those files at once, before the page arrives and without asking the page. The check
serves a page that announces two preloads this way: a script from an ad host the bundled lists block (the
first plain host rule of EasyList) and a style sheet from a plain host. The names are sent to a local
server by host-resolver rules; every other name fails, so nothing leaves the PC. The server writes down
which hosts were asked.

    native     native blocking on: the ad host is never asked, the plain host is
    control    native blocking off: both are asked (this also shows the browser acts on early hints)
    site-off   ads allowed on the page's site: both are asked

    py -3 -I tools/qa/adblock_earlyhints_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

/// tools/qa/adblock_header_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-header-check`
pub const HEADER_DOC: &str = r#"Native ad blocking, `$header` rules, checked end to end and offline (ROADMAP P5.26).

A `$header` rule ends a request when the server's answer carries a header the rule names. The check takes
real rules from the browser's bundled lists, one of each kind it can build a request for:

    name       a script whose answer has the header the rule names
    value      a script whose answer has the header with the text the rule names
    redirect   a script that is sent on to another address, by a redirect of the kind the rule names
    frame      a frame whose answer has the header the rule names

Every case has two sides: an address whose server answers as the rule says, and one of the same shape whose
server does not. The names are sent to a local server by host-resolver rules; every other name fails, so
nothing leaves the PC. A page on another site asks for both sides of every case and reports what became
of them, in three modes:

    control    native blocking off: everything loads
    native     native blocking on: the answer with the header ends the request, the other one loads
    site-off   ads allowed on the page's site (the per-site switch): everything loads

    py -3 -I tools/qa/adblock_header_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every case passes in every mode.
"#;

/// tools/qa/adblock_uritransform_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-uritransform-check`
pub const URITRANSFORM_DOC: &str = r#"Native ad blocking, `$uritransform`, checked end to end and offline (ROADMAP P5.26).

A `$uritransform` rule makes another address of a request's own, with a regular expression and a
replacement. The check takes two real rules from the browser's bundled lists, the first of each kind
whose address pattern ends with the plain text it replaces:

    page     a page's own address: the browser goes to the changed address, by a redirect it sees
    script   a script of a page: it is fetched from the changed address of the same site, and runs

The rules' site names and the page's are sent to a local server by host-resolver rules; every other
name fails, so nothing leaves the PC. The server writes down every address it is asked for. With native
blocking on, only the changed address may be asked for; with blocking off (control), and with ads allowed
on the page's site (site-off), only the address as it was.

    py -3 -I tools/qa/adblock_uritransform_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every case passes in every mode.
"#;

/// tools/qa/adblock_htmlfilter_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-htmlfilter-check`
pub const HTMLFILTER_DOC: &str = r#"Native ad blocking, what uBlock Origin does to an answer before the page reads it (in Firefox; here in every
page), checked end to end and offline (ROADMAP P5.66).

HTML filtering (`site##^script:has-text(...)`) takes elements out of a page's HTML before it is parsed;
`site##^responseheader(refresh)` takes a header out of a page's answer; `||site^$replace=/a/b/` replaces a text in
an answer, a page's and a script's. My filters bring the rules (allowed to use what needs trust, which the last two
need). A local server serves the pages under names of their own (host-resolver rules; every other name fails, so
nothing leaves the PC). Steps:

    html      a script with the words a rule names does not run and is not in the page; the other one runs
    meta      a <meta http-equiv="refresh"> a rule names is taken out: the page stays
    header    a "Refresh" header a rule names is taken out: the page stays
    replace   a text in the page and in its script is replaced
    logger    the logger lists the HTML filter and the replacement that acted
    other     a page of another site keeps all of it
    except    #@#^ takes the HTML filter back on a site
    structure (P5.68) rules on the page's structure (`:upward()`, `:has()` in `:not()`, combinators): a script
              they name does not run where their conditions hold, and runs where they do not

    py -3 -I tools/qa/adblock_htmlfilter_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_cname_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-cname-check`
pub const CNAME_DOC: &str = r#"Thoron adblock's CNAME uncloaking, checked end to end and offline (ROADMAP P5.18).

A tracker can hide under a site's own name: in DNS, metrics.news.example is a name for the tracker's host, so
a rule for the tracker never sees it. The network tells the browser a host's canonical names with each answer;
Thoron adblock holds them against the lists, as uBlock Origin does on Firefox. Here a local server answers for
every name (host-resolver rules; nothing leaves the PC), and a switch the browser only accepts for answers from
127.0.0.1 gives the canonical names DNS would. "My filters" name the tracker. Steps:

    hidden    an image from a host whose canonical name is the tracker is blocked (its first request reaches
              the server: the name comes with the answer)
    learned   the next request to that host is blocked before it leaves: the server never sees it
    kept      a canonical name no list names, one of the site's own (uBlock Origin's cnameIgnore1stParty) and a
              host an exception rule allows (cnameIgnoreExceptions) all load
    off       with "Uncloak canonical names" off, the hidden tracker loads again (and on again afterwards)
    cost      what the look at a canonical name adds: images from a host with one (checked, let through)
              against images from a host without, taken in turns; the middle times may differ by 15 ms at most

    py -3 -I tools/qa/adblock_cname_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_fakes_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-fakes-check`
pub const FAKES_DOC: &str = r#"Thoron adblock, a blocked request that the page's own scriptlet would answer, checked end to end and offline
(ROADMAP P5.72).

uBlock Origin's `prevent-xhr` (`no-xhr-if`) answers the requests it matches inside the page, with an empty
success, so the page never learns they were blocked. Google Docs needs that: its lists block Docs' `/logImpressions`
calls, and a page that meets the network's refusal instead keeps showing "Trying to connect". A page that started
without its scriptlets (Thoron adblock still loading at start, or off for a while) would meet that refusal; so the
network gives such a request the very answer the scriptlet would. A worker never gets scriptlets, so a worker's
request shows what the network does. A local server serves the test page under a name of its own (host-resolver
rules; every other name fails, so nothing leaves the PC); My filters block two of its addresses and hold one
`no-xhr-if` for the first. Steps:

    page     the page's own call to the first address: answered in the page (status 200, empty), never sent
    worker   a worker's call to it: answered by the network the same way (status 200, empty), never sent
    plain    a worker's call to the second address, which no scriptlet answers: refused (status 0), never sent

    py -3 -I tools/qa/adblock_fakes_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_largemedia_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-largemedia-check`
pub const LARGEMEDIA_DOC: &str = r#"Native ad blocking, "Temporarily allow large media", checked end to end and offline (ROADMAP P5.62).

As uBlock Origin: with "no large media" on for a site, a video over the size set is stopped, and gets a bar to
click; a real click lets large media through on that site until the browser closes, and the video loads. A
local server serves a page with a video of 200 kB (host-resolver rules; every other name fails, so nothing
leaves the PC). Steps:

    blocked   with the site's large media switch on, the video is stopped and a bar is put after it
    script    the page cannot reach what the bar calls, and a click the page makes itself changes nothing
    click     a person's click on the bar: the video is asked for again and let through (the logger)
    other     another site still has its large media stopped

    py -3 -I tools/qa/adblock_largemedia_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_urlrules_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-urlrules-check`
pub const URLRULES_DOC: &str = r#"Native ad blocking, uBlock Origin's dynamic URL filtering in My rules, checked end to end and offline
(ROADMAP P5.60).

A rule `source address type action` decides for the requests whose address starts with `address`, before the
rules of hosts: the longest address first; `noop` leaves the request to the filter lists. A local server serves
a page that loads two scripts of one host, one under /lib/ and one under /extra/ (host-resolver rules; every other
name fails, so nothing leaves the PC). Steps:

    block     "* http://lib-host.test/extra/ * block": the /extra/ script is blocked, the /lib/ one loads
    allow     the host blocked, "page-host.test http://lib-host.test/lib/ * allow": only the /lib/ one loads
    noop      the host blocked, "* http://lib-host.test/extra/ * noop": only the /extra/ one loads (no list has it)
    why       the logger's "Why?" for the /extra/ script names the address rule
    problems  an address rule with another scheme or an unknown type is named as no rule

    py -3 -I tools/qa/adblock_urlrules_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_urlskip_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-urlskip-check`
pub const URLSKIP_DOC: &str = r#"Native ad blocking, `$urlskip`, checked end to end and offline (ROADMAP P5.26).

A `$urlskip` rule sends a navigation to a tracking redirector straight to the address that is written
inside the redirector's own address. The check takes real rules from the browser's bundled lists: the
first one that reads the destination from a parameter, and the first one that also decodes it from
base64. Each rule's site name and a destination name are sent to a local server by host-resolver rules;
every other name fails, so nothing leaves the PC. The server writes down every request it gets.

With native blocking on:

    param    a navigation to the redirector: the destination is reached, the redirector is never asked
    base64   the same with a destination written in base64
    post     a form sent to the redirector with POST: it goes to the redirector as it is
    frame    the redirector inside a frame of a page: the frame goes to the redirector as it is

With native blocking off (control), a navigation to the redirector goes to the redirector.

    py -3 -I tools/qa/adblock_urlskip_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every scenario passes in both modes.
"#;

/// tools/qa/adblock_rules_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-rules-check`
pub const RULES_DOC: &str = r#"Native ad blocking, "My rules" (uBlock Origin's dynamic filtering), checked end to end and offline (ROADMAP
P5.44).

A local server serves a test page under a name of its own (host-resolver rules; every other name fails, so
nothing leaves the PC): a script from a plain host of another site, an image from an ad host EasyList blocks,
an image of the page's own site, and a script written in the page. The rules are saved on chrome://adblock as
a person would. Steps:

    none     no rules: the other site's script runs, the ad image is blocked, the page's script runs
    rules    `* * 3p-script block`, `<page> <ad host> * allow`, `<page> * inline-script block`: the other
             site's script is not asked for, the ad image is asked for (the rule beats the lists), the
             page's own script does not run; a line that is not a rule is named
    noop     `<page> * 3p-script noop` added: the other site's script runs again (the lists decide)
    switch   the setting that blocks third-party scripts on every site turned on: the other site's script
             is blocked again (a noop leaves it to the lists and the switches)
    allow    `<page> <other host> * allow` added: the other site's script runs (an allow rule beats the
             switch, as in uBlock Origin, where the switch is a rule too)

    py -3 -I tools/qa/adblock_rules_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_strict_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-strict-check`
pub const STRICT_DOC: &str = r#"Native ad blocking, strict blocking: a page the lists block is not opened, checked end to end and offline
(ROADMAP P5.37).

As in uBlock Origin, a page is blocked by a rule for whole pages (`$doc`, `$all`) or by a rule that names its
whole host (`||ads.example^`), and a page that says why is shown in its place. A local server answers for every
name used (host-resolver rules; every other name fails, so nothing leaves the PC) and writes down which hosts
were asked. The hosts come from the bundled lists: the first plain host rule of EasyList, the first `$doc` rule
and the first `$all` rule of uBlock Origin's badware list.

    control    native blocking off: every page opens
    native     the three pages are not opened and the blocked page names the site; a plain page opens; a plain
               page that redirects to a blocked host ends on the blocked page; a blocked redirector that names
               a plain address offers it as a link, and the link opens it
    site-off   ads allowed on the host of the plain host rule: its page opens

    py -3 -I tools/qa/adblock_strict_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

/// tools/qa/adblock_proceed_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-proceed-check`
pub const PROCEED_DOC: &str = r#"Native ad blocking, opening a page strict blocking stopped, as uBlock Origin's "Proceed", checked end to end
and offline (ROADMAP P5.49).

The choice is in the menu of the shield (chrome://adblock-menu.top-chrome, here opened as a tab, which works on
the active tab), not on the blocked page: a web page cannot press it. A local server answers for every name
used (host-resolver rules; every other name fails, so nothing leaves the PC). The hosts come from uBlock
Origin's badware list in the bundled lists: its first `$doc` rule and its first `$all` rule. Steps:

    blocked  the `$doc` host's page is blocked; the menu offers to open it
    now      "Open it now": the page opens, the menu no longer offers it, and no switch was saved
    other    the `$all` host's page is still blocked (only that site was opened)
    always   "Always on this site" on it: the page opens and the switch "no-strict" is saved for its host

    py -3 -I tools/qa/adblock_proceed_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_hosts_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-hosts-check`
pub const HOSTS_DOC: &str = r#"Thoron adblock, lines that only name a host: the host is stopped, checked end to end and offline (ROADMAP S.14).

Lists of harmful sites are often written as plain host names ("bad.example"), or as a hosts file
("0.0.0.0 bad.example"). uBlock Origin reads such a line as the rule for that whole host; a parser of filter
rules alone takes it for a piece of text, which never stops a page. Here three such lines are typed into "My
filters"; a local server answers for every name used (host-resolver rules; every other name fails, so nothing
leaves the PC) and writes down which hosts were asked. Steps:

    before    without the lines every page opens
    stopped   the page of a host named plainly and the page of a host named as in a hosts file are not opened
              (the blocked page names the site, the server is not asked), also under another name of the host
    others    a page that only mentions such a host in its address opens, and so does the page of another host

    py -3 -I tools/qa/adblock_hosts_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_handover_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-handover-check`
pub const HANDOVER_DOC: &str = r#"Native ad blocking on by default, and the hand-over from uBlock Origin, checked end to end and offline
(ROADMAP P5.17, P5.24).

The browser is started as a person starts it, without switches for the blocker and with its preinstalled
extensions. A local server serves a page with an image from a host a rule of My filters blocks (host-resolver
rules; every other name fails, so nothing leaves the PC). Steps:

    default   a new profile: the built-in blocker is on with no switch (the image is never asked for), and no
              uBlock Origin is put into it
    off       "Thoron adblock" off: a new profile gets the built-in uBlock Origin, as before
    kept      that profile started again with the built-in blocker on: uBlock Origin is still there and on
    both      the menu says that both are on; "Keep both" hides it for good, also when the menu opens again

    py -3 -I tools/qa/adblock_handover_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// tools/qa/adblock_site_switch_check.py's docstring: the help of `thoron-qa-adblock-engine adblock-site-switch-check`
pub const SITE_SWITCH_DOC: &str = r#"Native ad blocking, per-site switch, checked offline (ROADMAP P5.16).

Thoron's native ad blocking uses Chromium's per-site "Ads" setting as its switch: page info and
Settings > Site settings show it, "Allow" turns blocking off on that site, and an "Allow" default turns
it off everywhere. The setting lives in the profile with the person's other site settings.

Each mode starts the browser headless on a throwaway profile (sandbox on, DevTools on 127.0.0.1 only)
with the ThoronNativeAdblock feature, makes the choice the way the Settings page does (its own
`chrome.send` handlers on chrome://settings), then opens the local ad test page of
`thoron-browser-checks mv2-check` (offline: only the ad host and 127.0.0.1 resolve):

    none        no choice made: every ad request is blocked; the page's blocked count (behind the address bar
                badge) covers every blocked request; the Ads page in Settings uses Thoron's labels
                ("Ads and trackers"), not upstream's "Intrusive ads"
    site        ads allowed on 127.0.0.1: none is blocked
    everywhere  ads allowed by default: none is blocked
    restart     the "site" profile after a normal browser exit, with no new choice: the browser kept it,
                and still blocks nothing there

    py -3 -I tools/qa/adblock_site_switch_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;
