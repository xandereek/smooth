# Smooth — Features, Shortcuts & Power-User Cheat Sheet

A quick reference of everything built into `xandereek/smooth` so none of the handy shortcuts or hidden features get forgotten.

---

## 1. Smart Clipboard (`Win+V`) — Memory-Only

Clipboard history stays **strictly in RAM** (wiped from disk on startup and exit, text buffers volatile-zeroed in memory on delete/clear/exit, and password-manager & secret-looking strings are skipped).

| Shortcut / Action | What it does |
|---|---|
| `Win+V` | Open clipboard history (type immediately to search) |
| `Enter` | Paste selected item into the window you were using |
| `Shift+Enter` | **Paste clean plain text** — strips messy newlines, tabs, zero-width/non-breaking spaces, and curly quotes into clean single-spaced text |
| `Ctrl+Enter` or `Ctrl+C` | Copy item to clipboard without pasting |
| `Ctrl+P` | Pin / unpin an item so **Clear everything** keeps it |
| `Ctrl+Tab` | Cycle filter tabs (*All → Pictures → Texts → Files*) |
| `Space` | Enlarge / preview (shows QR code for links) |
| `Del` | Delete selected item |

### Automatic Smart Actions (Preview Pane & Right-Click Menu)
- **Colors (`#3b82f6`, `#3bf`, `rgb(59, 130, 246)`):** renders a full color swatch with one-click **HEX**, **RGB**, and **HSL** copy buttons.
- **Multi-line / messy text:** shows a one-click **Paste plain** button (`Shift+Enter`).
- **URL-encoded text (`%20`, `%3A%2F%2F`, `+` in queries):** shows a one-click **Decode URL** copy button.
- **Minified JSON (`{"a":1,"b":[2,3]}`):** shows a one-click **Format JSON** pretty-printer button.
- **Readable Base64 (`SGVsbG8gd29ybGQh`):** shows a one-click **Decode Base64** copy button.
- **Images & Screenshots:** one-click OCR (**Copy the text in it**), **Draw on it**, and **Show in folder** (screenshots auto-save to `Pictures\Screenshots`).

---

## 2. Supercharged Start / Command Palette (`Win`)

Press `Win` (or `Ctrl+Esc`) and start typing:

### Unit & Number-Base Converter (`Enter` copies the result)
Supports `to`, `in`, `->`, `=>`, `as`, or `=`:
- **Length & Height:** `100 km to mi`, `6 ft to cm`, `5'11" to cm`, `12 in to mm`, `500 m to ft`
- **Mass / Weight:** `180 lb to kg`, `75 kg to lbs`, `16 oz to g`
- **Temperature:** `72 f to c`, `22 c to f`, `-40c to f`, `300 k to c`
- **Volume:** `1 gal to l`, `500 ml to floz`, `2 cups to ml`
- **Speed:** `60 mph to kmh`, `100 km/h to mph`, `10 m/s to mph`
- **Data & Transfer Rates:** `16 gb to mb`, `1 tb to gib`, `100 mbps to mb/s`
- **Time & Area:** `90 min to hr`, `2.5 days to hours`, `1000 sqft to sqm`, `1 acre to sqft`
- **CSS:** `24 px to rem`, `1.5 rem to px`
- **Number Bases:** `255 to hex` (`0xFF`), `0xff to dec` (`255`), `42 to bin` (`0b101010`), `255 to oct` (`0o377`)

### Calculator & Dates
- **Math:** `2*(3+4)`, `sqrt(2)`, `15% of 80`, `45000.55*12`
- **Dates:** `today + 90`, `2027-02-01 - 2026-12-24`

### Quick System & Power Commands
- **`kill <app>`** — live-matches open apps and force-ends their tasks (`→` for graceful close)
- **`close <app>`** — live-matches open apps and closes their windows gracefully (`→` for force end)
- **`todo <text>`** — adds a to-do directly to the Home panel (supports natural dates like `todo call dentist tomorrow`)
- **`timer 10`** — starts a 10-minute timer in the pill
- **`empty bin`** / **`empty recycle bin`** — empties the Windows Recycle Bin
- **`dark mode`** / **`light mode`** — switches Windows & apps between dark and light themes
- **`night light`** — toggles Windows Night Light
- **`dnd`** / **`do not disturb`** — toggles Do Not Disturb
- **`mute`** / **`unmute`** — toggles system audio mute
- **`airplane mode`** — toggles Airplane mode
- **`ip`** / **`copy local ip`** — copies your machine's local IPv4 address
- **`restart explorer`** — restarts Windows Explorer cleanly
- **`lock`**, **`sleep`**, **`hibernate`**, **`restart`**, **`shut down`**, **`sign out`**

### Web Shortcuts & Custom Aliases
- **Instant web search (`Shift+Enter`):** type anything in Start and press **`Shift+Enter`** to immediately search it in your default browser (even if apps or files match first).
- **Google & default engine prefixes:** `g <query>` or `google <query>` (Google search), `? <query>` (your configured default search engine)
- **Other built-in prefixes:** `yt <query>` (YouTube), `gh <query>` (GitHub), `wiki <query>` / `w <query>` (Wikipedia), `maps <query>`, `so <query>` (Stack Overflow), `crates <query>`
- **Custom shortcuts (*Settings → Start and search → Custom shortcuts*):**
  - Parameterized search: `r = https://www.reddit.com/r/%s` → type `r rust` in Start
  - Direct jump: `mail = https://mail.google.com` → type `mail` in Start
  - Local folder/app: `code = C:\Users\Admin\Desktop\Code` → type `code` in Start
  - Your custom shortcuts are preserved even if you reset settings.

---

## 3. Desktop Shell & Glass Features

- **Crystal Liquid Glass (*Settings → Appearance*):**
  - **Live windows** (default): real-time GPU refraction via `WCA_EXCLUDED_FROM_DDA` — stays visible in `Win+Shift+S`, Snipping Tool, and Windows Graphics Capture (`WGC`) apps.
  - **Wallpaper**: same crystal refraction shader on the sharp wallpaper — stays visible even in DXGI-only screen shares (e.g. Discord full-screen DXGI capture).
- **Floating Media Controls Pill:** hover the music pill to open **Previous / Play-Pause / Next** beside it without covering the song title/waveform; pill width locks while open so skipping never drops controls. Switchable back to inline controls under *Settings → Islands → Pill → Music controls*.
- **Layered `Win+X` Power Submenu:** press `Win+X`, `U`, `U` to shut down (`R` Restart, `S` Sleep, `H` Hibernate, `I` Sign out, `L` Lock). `Esc` or `←` closes only the submenu.
- **Quick Settings:** click a wide tile's card body (**Sound**, **Wi-Fi**, **Bluetooth**, **VPN**) to open details, click its round icon to toggle/mute, and press `Esc` inside any sub-page to go back.
- **Bar & Switcher:** middle-click an app icon to close its windows; `Alt+Tab` opens instantly with click-only selection and type-to-filter (`Del` / `Ctrl+W` closes a window).

---

## 4. Two-Way Google Calendar & Google Tasks (*Settings → Weather and accounts*)

Smooth integrates 2-way **Google Calendar** and **Google Tasks** directly into the Home panel with zero new dependencies and zero background overhead when disconnected:

- **Google Calendar:** events from your primary calendar merge into Home's Calendar, day dots, meeting **Join** buttons (Google Meet / Zoom / Teams), reminders, and the pill's "next event" indicator. Typing into **"Add to today: lunch 13:00"** creates a real Google Calendar event (timed or all-day), and clicking **×** deletes it on Google Calendar too. If offline, events are saved locally so nothing is lost.
- **Google Tasks:** syncs your default Google Tasks list into Home's **To do** tab and Start's `todo <text>` command. Adding, checking off, or deleting a task updates Google Tasks immediately (local-only tasks stay untouched).
- **Security & privacy:** uses OAuth 2.0 PKCE loopback (`127.0.0.1` ephemeral port open only during sign-in), requests only `calendar.events` and `tasks` scopes, seals tokens on disk with Windows **DPAPI** (`%LOCALAPPDATA%\Smooth\google.bin`), and never writes secrets or tokens into `config.toml`.
- **1-minute setup:**
  1. In [Google Cloud Console](https://console.cloud.google.com/), create a project and enable **Google Calendar API** and **Google Tasks API**.
  2. Under *APIs & Services → OAuth consent screen*, add your Google email as a **Test user**.
  3. Under *APIs & Services → Credentials → Create Credentials → OAuth client ID*, choose **Desktop app**.
  4. Paste the **Client ID** (and **Client secret** if Google shows one) into *Settings → Weather and accounts → Google Calendar & Tasks* and click **Connect**.

---

## 5. Back Burner / Future Ideas

- **Google Messages & WhatsApp quick-reply / drawer:** native quick-reply for incoming messages (via Windows notification inline replies) and an optional on-demand WebView2 messaging drawer.
- **One-click "Screen-share safe" tile in Quick Settings:** quick toggle between *Live windows* and *Wallpaper* Liquid Glass before sharing screen on DXGI-only apps.
- **Liquid Glass tuning sliders:** expose refraction strength, corner prism intensity, and clarity presets (*Crystal* / *Balanced* / *Smoked*) in *Settings → Appearance*.
- **Interactive scrub bar in floating media controls pill** + optional subtle album-art rim glow.
