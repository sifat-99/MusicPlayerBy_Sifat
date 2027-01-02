# Setting up the Google login

The login is optional. It shows your own YouTube playlists (private ones too) and your liked
music in ZOFIO. Everything else works without it, including playlists that you save with a link.

Google wants every copy of an app to be registered by whoever uses it. This takes about ten
minutes, once, and costs nothing. Do it with the Google account whose playlists you want to see.

## 1. Make a project for personal use

1. Open <https://console.cloud.google.com/auth/overview/personal>.
2. Create a project. Any name will do, such as `My music`.
3. As the application type, choose **Desktop app**.
4. Agree to the terms and press **Continue**.
5. Google shows a **Client ID** and a **Client secret**. Keep this window open, or save both:
   the secret is shown only once.

An app for personal use works only with your own account. In return, Google does not review it
and the login does not run out after a week.

## 2. Allow it to read from YouTube

1. Open <https://console.developers.google.com/apis/library> and check that your project is
   chosen at the top.
2. Search for **YouTube Data API v3**, open it and press **Enable**.

## 3. Computer: log in

1. In ZOFIO, open **Settings**, then **Log in with Google**.
2. Paste the client ID and the client secret, and press **Log in**.
3. Your browser opens. Choose your account and allow ZOFIO to see your YouTube account.

Both texts stay on your computer. Never put them into this repository: it is public.

## 4. Android: tell Google about the app

Phones use the Google account that is already on them, so there is nothing to paste. Google only
has to know which app is asking:

1. Open <https://console.developers.google.com/auth/clients> and press **Create client**.
2. Choose **Android**.
3. Package name: `com.sifat.dev.zofio`
4. SHA-1 certificate fingerprint: that of the key the app is signed with. For an app built on
   your own computer:

   ```bash
   keytool -list -v -keystore ~/.android/debug.keystore -alias androiddebugkey -storepass android
   ```

   For any other APK:

   ```bash
   apksigner verify --print-certs ZOFIO.apk
   ```

5. Press **Create**. It may take a few minutes until the login works on the phone.

The APKs that GitHub builds are signed with another key than those from your computer. Each key
needs a client of its own.

## Good to know

- ZOFIO can only read. It cannot change, add or delete anything in your account.
- Google does not tell apps which playlists you have **saved from others**, or what YouTube
  recommends to you. Save such playlists with their link instead: **Library**, **From YouTube**.
- "For you" on Home comes from what you play and like in ZOFIO, not from your Google account.
- What came from your account is deleted when you log out, and after 30 days at the latest.
- You can end the access at any time, in ZOFIO or at <https://myaccount.google.com/connections>.

## If it does not work

| ZOFIO says | What to do |
| --- | --- |
| YouTube is not turned on in your Google project yet | Do step 2, then wait a minute. |
| This is not a client ID | Copy the client ID again. It ends with `.apps.googleusercontent.com`. |
| Google refused this: … | Often the secret is wrong or incomplete: copy both texts again. If the secret is lost, create a new client of the type "Desktop app" and enter it with **Use another client ID** in the settings. |
| This phone has no Google services | The login needs Google Play services. Saving playlists with a link works without them. |
| Google does not know this app yet | Check the package name and the SHA-1 in step 4. |
| Google does not answer any more questions today | A project has a limit for each day. It starts again the next day. |
