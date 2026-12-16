import { api, listenWindowState, listenYtmAccount } from "$lib/ipc";
import { applyThemeToDocument } from "$lib/theme/archetypes";
import {
  DEFAULT_SETTINGS,
  type AppInfo,
  type AppSettings,
  type NavRoute,
  type RightDrawerTab,
  type WindowRuntimeState,
  type YtmAccountStatus,
} from "$lib/types";

export interface ToastItem {
  id: string;
  message: string;
  tone: "info" | "success" | "warning";
}

class AppStore {
  ready = $state(false);
  appInfo = $state<AppInfo | null>(null);
  settings = $state<AppSettings>(structuredClone(DEFAULT_SETTINGS));
  windowState = $state<WindowRuntimeState>({
    focused: true,
    visible: true,
    mini: false,
    maximized: false,
  });
  ytmAccount = $state<YtmAccountStatus>({
    signedIn: false,
    displayName: null,
    handle: null,
    email: null,
    avatarUrl: null,
    isPremium: false,
    channelId: null,
    dataSyncId: null,
  });

  route = $state<NavRoute>({ kind: "home" });
  private navHistory = $state<NavRoute[]>([{ kind: "home" }]);
  private navIndex = $state(0);

  sidebarCollapsed = $state(false);
  commandPaletteOpen = $state(false);
  createPlaylistOpen = $state(false);
  rightDrawer = $state<RightDrawerTab | null>(null);
  openTrackMenuKey = $state<string | null>(null);
  toasts = $state<ToastItem[]>([]);

  private settingsSaveTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingSettingsPatch: Record<string, unknown> = {};
  private settingsSeq = 0;

  get canGoBack(): boolean {
    return this.navIndex > 0;
  }

  get canGoForward(): boolean {
    return this.navIndex < this.navHistory.length - 1;
  }

  async init(): Promise<() => void> {
    const [info, settings, winState, ytm] = await Promise.all([
      api.getAppInfo(),
      api.getSettings(),
      api.getWindowState(),
      api.getYtmAccountStatus(),
    ]);

    this.appInfo = info;
    this.settings = settings;
    this.windowState = winState;
    this.ytmAccount = ytm;
    this.syncDocumentTheme();
    this.ready = true;

    const unlistenWindow = await listenWindowState((next) => {
      this.windowState = next;
      this.syncDocumentTheme();
    });
    const unlistenYtm = await listenYtmAccount((account) => {
      const wasSignedIn = this.ytmAccount.signedIn;
      this.ytmAccount = account;
      if (account.signedIn && !wasSignedIn) {
        this.toast(
          account.isPremium
            ? `Connected ${account.displayName ?? "YouTube Music"} (Premium)`
            : `Connected ${account.displayName ?? "YouTube Music"}`,
          "success"
        );
      }
    });

    if (ytm.signedIn) {
      void api
        .refreshYtmAccount()
        .then((fresh) => {
          this.ytmAccount = fresh;
        })
        .catch(() => {
          // Silent background refresh on startup; keep cached status if offline.
        });
    }

    return () => {
      unlistenWindow();
      unlistenYtm();
    };
  }

  syncDocumentTheme(): void {
    applyThemeToDocument(this.settings, {
      micaSupported: this.appInfo?.micaSupported ?? false,
      focused: this.windowState.focused,
      visible: this.windowState.visible,
    });
  }

  navigate(next: NavRoute): void {
    const current = this.route;
    if (JSON.stringify(current) === JSON.stringify(next)) return;
    const truncated = this.navHistory.slice(0, this.navIndex + 1);
    truncated.push(next);
    this.navHistory = truncated;
    this.navIndex = truncated.length - 1;
    this.route = next;
  }

  goBack(): void {
    if (!this.canGoBack) return;
    this.navIndex -= 1;
    this.route = this.navHistory[this.navIndex];
  }

  goForward(): void {
    if (!this.canGoForward) return;
    this.navIndex += 1;
    this.route = this.navHistory[this.navIndex];
  }

  private applyOptimisticSettings(patch: Partial<AppSettings> | Record<string, unknown>): void {
    this.settings = {
      ...this.settings,
      ...(patch as Partial<AppSettings>),
      effects:
        "effects" in patch && patch.effects && typeof patch.effects === "object"
          ? { ...this.settings.effects, ...(patch.effects as Partial<AppSettings["effects"]>) }
          : this.settings.effects,
    };
    this.syncDocumentTheme();
  }

  async updateSettings(patch: Partial<AppSettings> | Record<string, unknown>): Promise<void> {
    this.applyOptimisticSettings(patch);
    const nextPending = { ...this.pendingSettingsPatch };
    for (const key of Object.keys(patch)) {
      if (
        key === "effects" &&
        patch.effects &&
        typeof patch.effects === "object" &&
        nextPending.effects &&
        typeof nextPending.effects === "object"
      ) {
        const nextEffects = { ...(nextPending.effects as Record<string, unknown>) };
        for (const ek of Object.keys(patch.effects as Record<string, unknown>)) {
          delete nextEffects[ek];
        }
        if (Object.keys(nextEffects).length === 0) {
          delete nextPending.effects;
        } else {
          nextPending.effects = nextEffects;
        }
      } else {
        delete nextPending[key];
      }
    }
    this.pendingSettingsPatch = nextPending;
    if (Object.keys(this.pendingSettingsPatch).length === 0 && this.settingsSaveTimer !== null) {
      clearTimeout(this.settingsSaveTimer);
      this.settingsSaveTimer = null;
    }

    const seq = ++this.settingsSeq;
    try {
      const persisted = await api.updateSettings(patch);
      if (
        seq === this.settingsSeq &&
        Object.keys(this.pendingSettingsPatch).length === 0 &&
        this.settingsSaveTimer === null
      ) {
        this.settings = persisted;
        this.syncDocumentTheme();
      }
    } catch (err) {
      if (seq === this.settingsSeq) {
        try {
          this.settings = await api.getSettings();
          this.syncDocumentTheme();
        } catch {
          // keep current view if reload fails
        }
      }
      this.toast(`Could not save setting: ${String(err)}`, "warning");
    }
  }

  updateSettingsDebounced(
    patch: Partial<AppSettings> | Record<string, unknown>,
    delayMs = 250
  ): void {
    this.applyOptimisticSettings(patch);
    const nextPatch: Record<string, unknown> = {
      ...this.pendingSettingsPatch,
      ...(patch as Record<string, unknown>),
    };
    if (
      "effects" in patch &&
      patch.effects &&
      typeof patch.effects === "object" &&
      this.pendingSettingsPatch.effects &&
      typeof this.pendingSettingsPatch.effects === "object"
    ) {
      nextPatch.effects = {
        ...(this.pendingSettingsPatch.effects as Record<string, unknown>),
        ...(patch.effects as Record<string, unknown>),
      };
    }
    this.pendingSettingsPatch = nextPatch;

    if (this.settingsSaveTimer !== null) {
      clearTimeout(this.settingsSaveTimer);
    }
    this.settingsSaveTimer = setTimeout(() => {
      this.settingsSaveTimer = null;
      void this.flushPendingSettings();
    }, delayMs);
  }

  async flushPendingSettings(): Promise<void> {
    if (this.settingsSaveTimer !== null) {
      clearTimeout(this.settingsSaveTimer);
      this.settingsSaveTimer = null;
    }
    if (Object.keys(this.pendingSettingsPatch).length === 0) return;
    const payload = this.pendingSettingsPatch;
    this.pendingSettingsPatch = {};
    const seq = ++this.settingsSeq;
    try {
      const persisted = await api.updateSettings(payload);
      if (
        seq === this.settingsSeq &&
        Object.keys(this.pendingSettingsPatch).length === 0 &&
        this.settingsSaveTimer === null
      ) {
        this.settings = persisted;
        this.syncDocumentTheme();
      }
    } catch (err) {
      if (seq === this.settingsSeq) {
        try {
          this.settings = await api.getSettings();
          this.syncDocumentTheme();
        } catch {
          // keep current view if reload fails
        }
      }
      this.toast(`Could not save setting: ${String(err)}`, "warning");
    }
  }

  async toggleMiniMode(enable?: boolean): Promise<void> {
    const target = enable ?? !this.windowState.mini;
    try {
      this.windowState = await api.setMiniMode(target);
      this.syncDocumentTheme();
    } catch (err) {
      this.toast(`Mini player error: ${String(err)}`, "warning");
    }
  }

  toggleDrawer(tab: RightDrawerTab): void {
    this.rightDrawer = this.rightDrawer === tab ? null : tab;
  }

  toast(message: string, tone: ToastItem["tone"] = "info"): void {
    if (this.toasts[this.toasts.length - 1]?.message === message) return;
    const id = crypto.randomUUID();
    this.toasts = [...this.toasts, { id, message, tone }].slice(-4);
    setTimeout(() => {
      this.dismissToast(id);
    }, 3400);
  }

  dismissToast(id: string): void {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }
}

export const appStore = new AppStore();
