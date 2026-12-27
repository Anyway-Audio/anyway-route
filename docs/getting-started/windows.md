# Install on Windows (not supported yet)

**Anyway Route is not supported on Windows yet.** It has been built and tested on one Windows computer, but it has never been run on a real audio network. Sending from Windows worked in a test on a wired network with other computers: Route sending silence from its null card, and the `anyway` program sending a tone, arrived right on Linux, on a Mac and on Windows. Real sound from a sound card on Windows has not been sent: it has no virtual sound card yet. Install it only to try it and to tell us what happens, in [GitHub issues](https://github.com/Anyway-Audio/anyway-route/issues).

For Windows 10 or 11 on a 64-bit Intel or AMD processor.

## You need

- The computer connected to your audio network by an Ethernet cable, with the network set as **Private** (Settings, Network & internet, your connection, *Private network*).
- Speakers or headphones.

## 1. Install it

1. Open the [newest release](https://github.com/Anyway-Audio/anyway-route/releases) (the top one, a *Pre-release* until Anyway Route 0.1.0) and, under **Assets**, download `anyway-route-<version>-x86_64-pc-windows-msvc.msi`.
2. Open it. It is not signed yet, so Windows warns: **Windows protected your PC**: click **More info**, then **Run anyway**.
3. Windows asks **Do you want to allow this app to make changes to your device?**: click **Yes**.

It installs Anyway Route in `C:\Program Files\Anyway Route`, lets it through the Windows firewall on private and domain networks, starts it (hidden), and starts it each time you sign in. It adds **Anyway Route** to the Start menu, which opens the routing page.

The installer from the release that has the app has two buttons, **Install** (the app and the engine) and **Customize** (leave one out). Removing it in Settings, Apps keeps only your routes.

(`winget install Anyway.AnywayRoute` will work once Microsoft accepts the package; it is in review.)

**Or, with PowerShell** (into your own user folder, no installer):

1. Open **PowerShell** (Start menu, type *PowerShell*, press Enter). Not as administrator.
2. Copy these two lines into it and press Enter:

   ```
   irm https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.ps1 -OutFile install-anyway-route.ps1
   powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1
   ```

3. Windows asks **Do you want to allow this app to make changes to your device?** once: click **Yes**. That lets Anyway Route through the Windows firewall on private networks.

   It installs Anyway Route in your user folder and starts it, hidden, each time you log in. It prints where the routing page is, for example `http://192.0.2.10:8080/`.

Use one of the two, not both. To switch from the PowerShell copy to the installer, first run `powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1 -Uninstall`.

## 2. Check it is running

Click **Anyway Route** in the Start menu (installer), or open the address the PowerShell lines printed. If the Start-menu link opens nothing, the address is in the line starting `web:` of `%LOCALAPPDATA%\Anyway Route\output.log` (open it in Notepad). You should see the routing page, with this computer's name on it.

Next: [Your first route](first-route.md).

There is no Anyway Route sound card on Windows: `--card virtual` runs a card heard by nothing there.

## Update or remove

- **Update:** download and open the newer `.msi` (it replaces the one installed), or run the two PowerShell lines again.
- **See what it is doing:** open `%APPDATA%\Anyway Route\patch.engine.log` in Notepad (the installer's copy also writes `%LOCALAPPDATA%\Anyway Route\output.log`).
- **Remove it:** installer: Settings, Apps, **Anyway Route**, Uninstall. PowerShell: `powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1 -Uninstall`. Your routing is kept in `%APPDATA%\Anyway Route`.

More about the installer (what it changes, why a scheduled task): [packaging/windows.md](../packaging/windows.md).
