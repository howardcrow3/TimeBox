# Setting up signed TimeBox releases

Steps for Howard, in the order to do them. Parts 1 to 3 get a signed Windows and Mac release out. The rest can wait until the reason given in each part.

Never paste a secret into a chat, an issue or a file in this repository. It is public.

| Part | What it gets you | State on Dec 28, 2026 |
|---|---|---|
| 1. Signing values | Updates that install, and no "unknown developer" block on Mac | **To do.** The accounts all exist and work for CeeVee |
| 2. Check them | Proof, before anything is released | After part 1 |
| 3. First release | TimeBox 0.1.1 | After part 2 |
| 4. Google | Sending mail, then sign-in for people other than you | Client ID and secret are in place |
| 5. iPhone | TimeBox on your phone through TestFlight | Can start now. The build for it is not written yet |
| 6. Downloads at dl.turtlebox.studio | The same download address as the other apps | **Done** |
| 7. Sync service | The same tasks on every device | Being designed |

## 1. Signing values

There is nothing new to buy or apply for. CeeVee already signs with your Apple and Azure accounts: its 0.2.17 release on Dec 27 was notarized by Apple and its Windows installer passed Microsoft's signature check.

The values do have to be entered again here. CeeVee's are stored for CeeVee only, and GitHub never shows a saved secret, so you can't copy them from its settings page. Below is where to get each one.

Open [TimeBox's Actions secrets](https://github.com/howardcrow3/TimeBox/settings/secrets/actions) and use **New repository secret** for each. Use repository secrets, not environment secrets as in CeeVee.

### Update signing key (required)

| Secret | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Everything in the private key file that goes with `backer-updater.key.pub` (probably named `backer-updater.key`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Its password |

This must be the same key CeeVee uses. Look where you kept its backup, such as your password manager.

**If you can't find it, say so before the first release.** Nobody has a released copy of TimeBox yet, so it can still be given a new key of its own. After the first release the key can't simply be swapped: installed copies refuse updates signed with any other key. Keep two backups that are not on GitHub.

### Mac

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | Your certificate as text. See the steps below |
| `APPLE_CERTIFICATE_PASSWORD` | The password you choose in step 3 below |
| `APPLE_ID` | The email of your Apple developer account |
| `APPLE_PASSWORD` | An app-specific password, not your normal one. Make a new one named "TimeBox" at [account.apple.com](https://account.apple.com), under Sign-In and Security, App-Specific Passwords. CeeVee's keeps working |
| `APPLE_TEAM_ID` | `X68DUV4W5M` |

To get the certificate, if you no longer have the `.p12` file you made for CeeVee or Backer:

1. On the Mac that has it, open **Keychain Access**, choose the **login** keychain and then **My Certificates**.
2. Find **Developer ID Application: Howard Crow (X68DUV4W5M)**. It must have an arrow beside it that opens to show a private key. Without the key, the export is no use.
3. Right-click it, choose **Export**, keep the `.p12` format, save it as `cert.p12` on the Desktop and choose a password.
4. In Terminal, run `base64 -i ~/Desktop/cert.p12 | pbcopy`. The text is now on your clipboard, ready to paste into `APPLE_CERTIFICATE`.
5. Delete `cert.p12`, or move it to your password manager.

### Windows

You are **not** making a new app or a new client ID. TimeBox uses the app registration you already made for Backer. You copy two IDs from it and add one new client secret to it.

| Secret | New or reused? |
|---|---|
| `AZURE_CLIENT_ID` | Reused from Backer. Copy it |
| `AZURE_TENANT_ID` | Reused from Backer. Copy it |
| `AZURE_CLIENT_SECRET` | New. Azure never shows an old secret again, so TimeBox gets its own |

**Find Backer's registration**

1. Sign in to the [Azure portal](https://portal.azure.com).
2. In the search box at the top, type `App registrations` and open it.
3. Open the **All applications** tab and click the one you made for Backer.

Not sure which one it is? Search the portal for `HighTurtle` and open that signing account, then **Access control (IAM)**, **Role assignments**. The app listed with the role "Certificate Profile Signer" is the right one. If it isn't there, open the certificate profile `TurtlePersonal` and look at its Access control (IAM) instead.

**Copy the two IDs**

4. You are now on the app's **Overview** page. Copy **Application (client) ID** and save it in GitHub as `AZURE_CLIENT_ID`.
5. On the same page, copy **Directory (tenant) ID** and save it as `AZURE_TENANT_ID`. Ignore **Object ID**, which looks similar.

**Add the new secret**

6. In the menu on the left, open **Certificates & secrets**, then the **Client secrets** tab.
7. Press **New client secret**. Description: `TimeBox`. Choose when it expires and put that date in your calendar. Press **Add**.
8. The new row has two codes. Copy the one under **Value**, not the one under **Secret ID**, and save it in GitHub as `AZURE_CLIENT_SECRET`. Do it before leaving the page, because the Value is hidden for good afterwards. If you miss it, delete that row and add another.

Leave the older secrets in the list alone. Backer and CeeVee may be using them, and they keep working beside the new one.

The signing account's address and names (`HighTurtle`, `TurtlePersonal`) are already in the build. Microsoft now calls the service Artifact Signing. It used to be Trusted Signing.

Windows may still show a SmartScreen warning on the first downloads of a signed installer. Microsoft removes it as downloads add up. Signing makes the installer show your name as the publisher.

## 2. Check them

Open [Actions](https://github.com/howardcrow3/TimeBox/actions), choose **Check release secrets** and press **Run workflow**. It signs throwaway files and publishes nothing. All four jobs should turn green:

- **Update signing key**: the key and password match, and it is the key TimeBox trusts.
- **Mac signing**: the certificate works and Apple accepts the sign-in.
- **Windows signing**: Azure signs a test file.
- **Downloads**: a test file reaches dl.turtlebox.studio. This one already passes.

A red job names the value that is missing or wrong. If Windows signing says 403 or "forbidden", the app registration needs the role **Artifact Signing Certificate Profile Signer** on the certificate profile.

## 3. First release

1. In [Actions](https://github.com/howardcrow3/TimeBox/actions), choose **Release** and press **Run workflow**. Leave the branch as it is. The version and its notes are prepared in the code.
2. When it finishes, the installers are at dl.turtlebox.studio and on the [Releases page](https://github.com/howardcrow3/TimeBox/releases).
3. Install TimeBox from there on a Windows PC and on a Mac with Apple silicon. The Mac should open it with no "unidentified developer" message.

From then on, installed copies find each new release by themselves. The test builds you have now need to be replaced by hand once.

A release still goes out if the Apple or Azure values are missing, with a warning in the run and that system's installer unsigned. Without the update signing key it stops.

## 4. Google

The client ID and secret are already here. What is left happens in TimeBox's project in the [Google Cloud console](https://console.cloud.google.com/auth/overview).

**Now**

1. **Data Access**, Add or remove scopes: add `https://www.googleapis.com/auth/gmail.send` beside `gmail.readonly`. TimeBox needs it to send the replies you approve.
2. **Audience**: check that every Gmail address you want to connect is listed under test users.

While the project is in **Testing**, Google allows 100 test users and ends each sign-in after 7 days, so you will have to connect Gmail again every week.

**Before other people use it**

Under **Audience**, press **Publish app** and send the project for verification. Google lists 2 to 3 business days for the branding check and about 6 weeks for Gmail reading, without guaranteeing either. Until it is approved, people see an "unverified app" warning, and only 100 new users can ever get past it for the life of the project.

Google asks for:

- A public home page for TimeBox on `turtlebox.studio`, and a privacy policy on the same domain. **Neither page exists yet.** Claude can write both.
- `turtlebox.studio` confirmed as yours in Google Search Console.
- An unlisted YouTube video in English that shows the sign-in, the consent screen and what TimeBox does with mail.
- A written reason for each Gmail permission.

**The yearly security assessment.** Google requires a paid outside review (called CASA) of apps that store or send Gmail reading data through a server. TimeBox keeps mail on the computer, so as Google's rule is worded it should not apply. Google does not say outright that such apps are exempt, so ask during verification. A sync service that carried mail text would bring the review in, which is a good reason to keep mail out of it (part 7).

## 5. iPhone

You can do these steps now. The workflow that sends TimeBox to TestFlight is still to be written, and the secret names below are the ones it is planned to use.

1. **Register the app's ID.** In [Identifiers](https://developer.apple.com/account/resources/identifiers/list), press +, choose App IDs, then App. Description: `TimeBox`. Bundle ID: **Explicit**, `studio.turtlebox.timebox`.
2. **Create the app.** In [App Store Connect](https://appstoreconnect.apple.com/apps), press +, New App. Platform iOS, the bundle ID from step 1, SKU `timebox`. The name must be unique on the App Store and several apps already use close variants of "TimeBox". If it is refused, try `TimeBox by Turtlebox`. The name under the icon can still be TimeBox.
3. **Make a key for uploads.** In App Store Connect, open [Users and Access](https://appstoreconnect.apple.com/access/users), Integrations, App Store Connect API, and add a key named "TimeBox" with **Admin** access. Download the `.p8` file right away, because Apple offers it only once.
4. Add three repository secrets:

| Secret | Value |
|---|---|
| `APPLE_API_ISSUER` | The Issuer ID shown above the list of keys |
| `APPLE_API_KEY` | The Key ID of the new key |
| `APPLE_API_KEY_P8` | Everything in the `.p8` file, opened in a text editor |

5. **Add yourself as a tester.** In the app's **TestFlight** tab, add an internal testing group with yourself in it, then install the TestFlight app on your iPhone. Internal testers don't wait for an Apple review. Each build works for 90 days.

Gmail sign-in on the phone needs its own Google client: in the Google Cloud console, Clients, Create client, type **iOS**, bundle ID `studio.turtlebox.timebox`. It has no secret. Wait with this until sign-in on the phone is being built.

## 6. Downloads at dl.turtlebox.studio

Nothing to do. TimeBox's releases can write to the `timebox/` folder at dl.turtlebox.studio, and nowhere else there. This was tested on Dec 28, 2026 by writing a file and reading it back from the web. Installed copies look there for updates first, then at this repository's GitHub releases.

GitHub releases only work while the repository is public, so have at least one release out **before making it private**.

The permission covers releases from the current default branch and from `main`. If the default branch is ever given another name, change `TimeBoxBranch` in `infra/ceevee-updates/template.yaml` in the highturtle repository and run its download hosting workflow again.

## 7. Sync service

Keeping tasks the same on every device, and letting Claude chats add tasks, needs a small service that is always online. The plan is to run it on your AWS account. You agreed to it on Dec 28. It is being designed, with a monthly cost to look at first, and nothing has been set up yet.

## Dates to remember

| What | When | If it is missed |
|---|---|---|
| Apple Developer membership | Every year | New Mac and iPhone builds can't be signed |
| Developer ID certificate | Expires Nov 28, 2027 | New Mac releases can't be signed. Released copies keep working |
| Azure client secret | The expiry you chose when you made it | Windows signing fails until you make a new one |
| Azure identity validation | Shown in the Azure signing account. Microsoft sends reminders from 60 days before | Windows signing stops |

## Sources

- Google: [restricted scope verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification), [audience, test users and limits](https://support.google.com/cloud/answer/15549945)
- Microsoft: [Artifact Signing questions](https://learn.microsoft.com/en-us/azure/artifact-signing/faq), [roles](https://learn.microsoft.com/en-us/azure/artifact-signing/concept-resources-roles)
- Apple and Tauri: [iPhone signing](https://v2.tauri.app/distribute/sign/ios/), [App Store upload](https://v2.tauri.app/distribute/app-store/), [TestFlight](https://developer.apple.com/testflight/)
- CeeVee's own guide: [RELEASE_SETUP.md](https://github.com/howardcrow3/CeeVee/blob/main/docs/RELEASE_SETUP.md)
