# Secure connections (HTTPS)

From Thoron 0.1.7 (ROADMAP S.21; built and checked, not in a release yet), Thoron uses secure connections by default.

## 1. What changes

- When you open a page with an `http://` address, Thoron asks the site for its `https://` page first. Most
  sites have one, so the page just opens over a secure connection and you notice nothing.
- When a site has no `https://` page, Thoron stops and shows a warning page ("The connection to ... is not
  secure") before it loads the insecure one. Over plain `http://` anyone on the same network (a café's Wi-Fi, for example) can read what you send
  and change what you see.
- Private windows have used this since before 0.1.7.

## 2. Open one site anyway

1. On the warning page, check the address. If it is the site you meant to open, click **Continue to site**
   (**Go back** leaves it).
2. The page loads. Thoron remembers your choice for that site, so it does not warn you there again for a
   while.

Typical sites without `https://` are a router's or printer's settings page on your own network, and some
old or small sites.

## 3. Change the setting

1. Open `chrome://settings/security` (Settings > Privacy and security > Security).
2. Find **Always use secure connections**. When it is on, you choose between:
   - **Warns you for insecure public & private sites** (Thoron's default): also for private sites such as a
     company intranet or a router's page;
   - **Warns you for insecure public sites**: private sites open without a warning.

   Turned off, `http://` pages load without a warning, and Thoron still tries `https://` first where it can.

Your choice is kept: an update never turns it back on. A profile that never changed this setting gets the new
default with 0.1.7.
