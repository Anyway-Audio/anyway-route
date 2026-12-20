# Install on Windows (not supported yet)

**Anyway Route is not supported on Windows yet.** It has been built and tested on one Windows computer, but it has never been run on a real audio network. Sending audio from Windows is known not to work in tests. Install it only to try it and to tell us what happens, in [GitHub issues](https://github.com/Anyway-Audio/anyway-route/issues).

For Windows 10 or 11 on a 64-bit Intel or AMD processor.

## You need

- The computer connected to your audio network by an Ethernet cable, with the network set as **Private** (Settings, Network & internet, your connection, *Private network*).
- Speakers or headphones.

## 1. Install it

1. Open **PowerShell** (Start menu, type *PowerShell*, press Enter). Not as administrator.
2. Copy these two lines into it and press Enter:

   ```
   irm https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.ps1 -OutFile install-anyway-route.ps1
   powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1
   ```

3. Windows asks **Do you want to allow this app to make changes to your device?** once: click **Yes**. That lets Anyway Route through the Windows firewall on private networks.

It installs Anyway Route in your user folder and starts it, hidden, each time you log in. At the end it prints where the routing page is, for example `http://192.0.2.10:8080/`.

## 2. Check it is running

Open the address it printed in your browser. You should see the routing page, with this computer's name on it.

Next: [Your first route](first-route.md).

There is no Anyway Route sound card on Windows: `--card virtual` runs a card heard by nothing there.

## Update or remove

- **Update:** run the two lines of step 1 again.
- **See what it is doing:** open `%APPDATA%\Anyway Route\patch.log` in Notepad.
- **Remove it:** `powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1 -Uninstall`. Your routing is kept in `%APPDATA%\Anyway Route`.
