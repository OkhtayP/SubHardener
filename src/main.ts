import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import "./style.css";
import logoUrl from "./assets/logo.webp";

type ToolStatus = {
  ffmpegAvailable: boolean;
  ffmpegVersion: string | null;
  ffprobeAvailable: boolean;
  ffprobeVersion: string | null;
  message: string;
};

type PersianRenderingCapabilities = {
  ffmpegAvailable: boolean;
  ffmpegVersion: string | null;
  ffprobeAvailable: boolean;
  ffprobeVersion: string | null;
  subtitlesFilterAvailable: boolean;
  assFilterAvailable: boolean;
  libassAvailable: boolean;
  libassVersion: string | null;
  harfbuzzAvailable: boolean | null;
  harfbuzzVersion: string | null;
  fribidiAvailable: boolean | null;
  fribidiVersion: string | null;
  fontProvider: string | null;
  fontconfigInFfmpegBuild: boolean;
  persianRenderingStatus: "confirmed" | "unconfirmed" | "unsupported";
  summaryFa: string;
  diagnosticsFa: string[];
  warningsFa: string[];
};

type DiscoveredFont = {
  family: string;
  persianCapable: boolean;
  source: string;
  recommended: boolean;
};

type FontDiscoveryResult = {
  fonts: DiscoveredFont[];
  defaultFont: string | null;
  persianFontCount: number;
  warningFa: string | null;
  bundledFontsDir: string | null;
};

type AudioStream = {
  audioIndex: number;
  globalIndex: number;
  codec: string;
  channels: number | null;
  channelLayout: string | null;
  sampleRate: number | null;
  bitRate: number | null;
  language: string | null;
  title: string | null;
  isDefault: boolean;
};

type SubtitleStream = {
  subtitleIndex: number;
  globalIndex: number;
  codec: string;
  subtitleKind: string;
  language: string | null;
  title: string | null;
  supported: boolean;
  unsupportedReason: string | null;
};

type MediaInfo = {
  path: string;
  fileName: string;
  formatName: string;
  durationSeconds: number;
  durationKnown: boolean;
  sizeBytes: number | null;
  bitRate: number | null;
  videoCodec: string | null;
  videoGlobalIndex?: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  sampleAspectRatio: string | null;
  displayAspectRatio: string | null;
  rotation: number;
  audioStreams: AudioStream[];
  subtitleStreams: SubtitleStream[];
};

type ExternalSubtitleCheck = {
  path: string;
  formatLabel: string;
  isBitmap: boolean;
  supported: boolean;
  message: string;
  detectedEncoding: string | null;
  encodingConfidence: string | null;
  needsNormalization: boolean;
  isAssOrSsa: boolean;
  hasCustomStyles: boolean;
  styleCount: number;
  hasOverrideTags: boolean;
  referencedFonts: string[];
  warnings: string[];
};

type SizeEstimate = {
  estimatedBytes: number | null;
  minBytes: number | null;
  maxBytes: number | null;
  disclaimer: string;
};

type OutputContainer = "mp4" | "mkv";
type OutputProfile = "standard" | "tvCompatible" | "highQuality" | "custom";
type AudioMode = "auto" | "copy" | "aac";
type EncoderMode = "auto" | "hardware" | "software";
type VideoPreset =
  | "ultrafast"
  | "superfast"
  | "veryfast"
  | "faster"
  | "fast"
  | "medium"
  | "slow"
  | "slower"
  | "veryslow";

type Progress = {
  percent: number;
  indeterminate: boolean;
  outTimeSeconds: number;
  speed: string;
  encoder?: string;
  state: string;
};

type SubtitleSource =
  | { kind: "embedded"; subtitleIndex: number }
  | { kind: "external"; subtitlePath: string };

type SubtitleStyle = {
  fontName: string;
  fontSize: number;
  outline: number;
  bottomMargin: number;
  preserveAssStyle: boolean;
  textColor: string;
  backgroundColor: string | null;
  fontsDir: string | null;
};

type OutputSettings = {
  container: OutputContainer;
  profile: OutputProfile;
  crf: number;
  preset: VideoPreset;
  encoderMode: EncoderMode;
};

type AudioSettings = {
  selectedAudioIndices: number[] | null;
  mode: AudioMode;
  aacBitrateKbps: number | null;
  stereoDownmix: boolean;
};

type QueueJobStatus = "queued" | "running" | "done" | "failed" | "cancelled";

type QueueJob = {
  id: number;
  inputPath: string;
  fileName: string;
  subtitleSource: SubtitleSource | null;
  subtitleLabel: string;
  outputPath: string;
  style: SubtitleStyle;
  outputSettings: OutputSettings;
  audioSettings: AudioSettings;
  durationSeconds: number;
  status: QueueJobStatus;
  progress: number;
  indeterminate: boolean;
  error: string | null;
};

const QUEUE_STATUS_LABELS: Record<QueueJobStatus, string> = {
  queued: "در صف",
  running: "در حال تبدیل",
  done: "انجام شد",
  failed: "ناموفق",
  cancelled: "لغو شد"
};

const PROFILE_DESCRIPTIONS: Record<OutputProfile, string> = {
  standard: "تعادل بهینه بین کیفیت، حجم و سرعت (H.264 · CRF 20 · Veryfast · yuv420p).",
  tvCompatible:
    "پروفایل محافظه‌کارانه (H.264 Main + سطح تطبیقی بر اساس رزولوشن/نرخ فریم + صدای استریو AAC-LC) مناسب تلویزیون‌های قدیمی.",
  highQuality: "کیفیت بالاتر و حفظ جزئیات بیشتر (H.264 · CRF 17 · Slow · انکود نرم‌افزاری · حفظ حداکثری کیفیت صدا).",
  custom: "کنترل کامل CRF، Preset، کانتینر خروجی و نحوه پردازش ترک‌های صوتی."
};

const VIDEO_EXTENSIONS = new Set(["mkv", "mp4", "m4v", "mov", "avi", "webm", "ts", "mpeg", "mpg"]);
const SUBTITLE_EXTENSIONS = new Set(["srt", "ass", "ssa", "vtt", "sub", "idx", "sup"]);

let media: MediaInfo | null = null;
let externalSubtitle: string | null = null;
let externalSubtitleInfo: ExternalSubtitleCheck | null = null;
let selectedSubtitleIndex: number | null = null;
let selectedAudioIndices = new Set<number>();
let selectedContainer: OutputContainer = "mp4";
let selectedProfile: OutputProfile = "standard";
let persianCaps: PersianRenderingCapabilities | null = null;
let discoveredFonts: FontDiscoveryResult | null = null;
let busy = false;
let queueJobs: QueueJob[] = [];
let nextQueueJobId = 1;
let queueRunning = false;
let queueStopRequested = false;
let queueCancelCurrentRequested = false;
let runningQueueJob: QueueJob | null = null;
// ETA state for the conversion currently running (single-file or one queue
// job). Reset at the start of every conversion/job with that file's duration.
let conversionStartedAt: number | null = null;
let conversionDurationSeconds = 0;
let smoothedEtaSeconds: number | null = null;
let toastTimer: number | null = null;
let estimateTimer: number | null = null;

const savedTheme = (() => {
  try {
    return localStorage.getItem("subhardener-theme");
  } catch {
    return null;
  }
})();
document.documentElement.dataset.theme = savedTheme === "light" ? "light" : "dark";

const app = document.querySelector<HTMLDivElement>("#app")!;

app.innerHTML = `
  <div class="shell">
    <aside class="sidebar">
      <div class="brand-lockup">
        <img class="brand-logo" src="${logoUrl}" alt="SubHardener" />
        <div><div class="brand-name">SubHardener</div><div class="brand-subtitle">زیرنویس فارسی، روی ویدیو</div></div>
      </div>

      <nav class="nav-list" aria-label="ناوبری اصلی">
        <button class="nav-item active" data-view="convert"><span class="nav-icon">▦</span><span>تبدیل</span></button>
        <button class="nav-item" data-view="queue"><span class="nav-icon">≡</span><span>صف پردازش</span><span class="nav-badge hidden" id="queue-badge"></span></button>
        <button class="nav-item" data-view="settings"><span class="nav-icon">⚙</span><span>تنظیمات</span></button>
      </nav>
      <div class="sidebar-spacer"></div>
      <button class="theme-toggle" id="theme-toggle" type="button" aria-label="تغییر حالت روشن و تیره"><span class="theme-toggle-icon">☀</span><span class="theme-toggle-label">حالت روشن</span></button>
      <div class="privacy-card"><span class="privacy-dot"></span><div><strong>پردازش محلی</strong><small>فایل‌ها از دستگاه خارج نمی‌شوند</small></div><span class="lock-icon">⌑</span></div>
      <div class="sidebar-footer"><span>نسخه ۱.۰.۰</span><span class="version-dot"></span></div>
    </aside>

    <main class="main-area">
      <header class="topbar">
        <div class="breadcrumb"><span>کارگاه ویدئو</span><i>/</i><strong>تبدیل زیرنویس</strong></div>
        <div class="topbar-right"><span class="engine-indicator" id="engine-status"><span class="status-led"></span> در حال بررسی موتور</span><span class="top-divider"></span><span class="avatar">SH</span></div>
      </header>

      <section class="page-content" id="convert-view">
        <div class="page-heading">
          <div><div class="eyebrow">SUBTITLE BURN-IN / 01</div><h1>زیرنویس را به تصویر <em>بچسبان.</em></h1><p>ترک زیرنویس و صدا را انتخاب کن، پروفایل سازگار با تلویزیون را تنظیم کن و خروجی مستقل بساز.</p></div>
          <div class="heading-mark"><span>SH</span><small>LOCAL<br>PIPELINE</small></div>
        </div>

        <div id="persian-capability-banner" class="info-banner hidden"></div>

        <div class="workspace-grid">
          <div class="primary-column">
            <section class="panel source-panel">
              <div class="panel-heading"><div class="step-number">01</div><div><h2>فایل ویدئو</h2><p>یک فایل ویدئویی برای شروع انتخاب کن.</p></div><span class="panel-index">SOURCE</span></div>
              <div class="drop-zone" id="video-dropzone">
                <div class="drop-glyph"><span>🎬</span><i>⬆</i></div>
                <strong id="drop-title">ویدیو و زیرنویس را اینجا رها کنید</strong>
                <span id="drop-caption">MP4, MKV, SRT, ASS</span>
                <button class="button button-secondary" id="choose-video">یا انتخاب فایل از دستگاه</button>
              </div>
              <div class="media-card hidden" id="media-card">
                <div class="file-emblem">VID</div>
                <div class="media-main"><strong id="media-name"></strong><span id="media-meta"></span></div>
                <button class="icon-button" id="remove-video" title="حذف فایل انتخاب‌شده">×</button>
              </div>
              <div class="media-facts hidden" id="media-facts"></div>
            </section>

            <section class="panel subtitle-panel">
              <div class="panel-heading"><div class="step-number">02</div><div><h2>منبع زیرنویس</h2><p>یک ترک متنی داخلی یا فایل زیرنویس جداگانه انتخاب کن.</p></div><span class="panel-index">SUBTITLE</span></div>
              <div id="subtitle-empty" class="empty-note">ابتدا یک ویدئو انتخاب کن تا ترک‌های زیرنویس آن بررسی شوند.</div>
              <div id="subtitle-list" class="subtitle-list hidden"></div>
              <div class="external-row"><div><strong>زیرنویس جداگانه داری؟</strong><span id="external-label">فایل SRT، ASS، SSA یا VTT را اضافه کن.</span></div><button class="button button-outline" id="choose-subtitle">افزودن فایل <span>＋</span></button></div>
              <div id="subtitle-meta-card" class="subtitle-meta-card hidden"></div>
              <div id="subtitle-warning" class="warning-box hidden"></div>
              <button class="clear-external hidden" id="clear-external">حذف زیرنویس خارجی</button>
            </section>

            <section class="panel audio-panel">
              <div class="panel-heading"><div class="step-number">03</div><div><h2>ترک‌های صوتی</h2><p>یک یا چند ترک صوتی و نحوه پردازش صدا را انتخاب کن.</p></div><span class="panel-index">AUDIO</span></div>
              <div id="audio-empty" class="empty-note">ابتدا یک ویدئو انتخاب کن تا ترک‌های صوتی آن شناسایی شوند.</div>
              <div id="audio-list" class="audio-list hidden"></div>
              <div class="audio-controls">
                <div>
                  <label class="field-label" for="audio-mode">حالت پردازش صدا</label>
                  <select id="audio-mode" class="select-control">
                    <option value="auto" selected>خودکار (کپی در صورت سازگاری، وگرنه AAC)</option>
                    <option value="copy">کپی مستقیم (Stream Copy بدون افت کیفیت)</option>
                    <option value="aac">تبدیل به AAC-LC (سازگاری گسترده)</option>
                  </select>
                </div>
                <label class="checkbox-row">
                  <input type="checkbox" id="stereo-downmix" />
                  <span>تبدیل صدای چندکاناله (5.1) به استریو برای تلویزیون‌های قدیمی</span>
                </label>
              </div>
            </section>

            <section class="panel output-panel">
              <div class="panel-heading"><div class="step-number">04</div><div><h2>تنظیمات خروجی</h2><p>ظرف خروجی و پروفایل سازگاری را انتخاب کن.</p></div><span class="panel-index">OUTPUT</span></div>
              <div class="profile-row">
                <button type="button" class="profile-option selected" data-container="mp4"><span class="profile-check">✓</span><div><strong>MP4 · H.264</strong><span>سازگاری گسترده با تلویزیون‌ها</span></div><b>ACTIVE</b></button>
                <button type="button" class="profile-option" data-container="mkv"><span class="profile-check muted">○</span><div><strong>MKV · H.264</strong><span>پشتیبانی عالی از چند ترک صوتی</span></div><b>MKV</b></button>
              </div>

              <div class="profile-selector">
                <label class="field-label" for="output-profile">پروفایل خروجی</label>
                <select id="output-profile" class="select-control">
                  <option value="standard" selected>Standard — متعادل و استاندارد</option>
                  <option value="tvCompatible">TV Compatible — سازگار با تلویزیون‌های قدیمی</option>
                  <option value="highQuality">High Quality — کیفیت بالا</option>
                  <option value="custom">Custom — تنظیم دستی CRF و Preset</option>
                </select>
                <div class="profile-desc" id="profile-desc">${PROFILE_DESCRIPTIONS.standard}</div>
              </div>

              <div class="profile-selector">
                <label class="field-label" for="encoder-mode">موتور انکود</label>
                <select id="encoder-mode" class="select-control">
                  <option value="auto" selected>خودکار — GPU در صورت وجود (NVENC / Quick Sync / AMF)، وگرنه CPU</option>
                  <option value="hardware">GPU — ترجیح کارت گرافیک (در صورت نبودن، CPU)</option>
                  <option value="software">CPU — فقط libx264 (سازگارترین حالت)</option>
                </select>
                <div class="profile-desc">در پروفایل‌های TV Compatible و High Quality برای حفظ سازگاری و کیفیت، همیشه از CPU استفاده می‌شود. نسخه Lite فقط انکودر نرم‌افزاری دارد.</div>
              </div>

              <div class="custom-output-grid hidden" id="custom-output-grid">
                <div>
                  <div class="range-heading"><label class="field-label" for="crf-slider">کیفیت (CRF)</label><output id="crf-value">20</output></div>
                  <input id="crf-slider" type="range" min="14" max="32" value="20" />
                  <small class="field-hint">عدد کمتر = کیفیت بالاتر و حجم بیشتر (بازه مجاز: 14 تا 32)</small>
                </div>
                <div>
                  <label class="field-label" for="preset-select">سرعت/فشرده‌سازی (Preset)</label>
                  <select id="preset-select" class="select-control">
                    <option value="veryfast" selected>veryfast (پیشنهادی — سریع)</option>
                    <option value="faster">faster</option>
                    <option value="fast">fast</option>
                    <option value="medium">medium (فشرده‌سازی بهتر، کندتر)</option>
                    <option value="slow">slow (فشرده‌سازی بهتر)</option>
                    <option value="slower">slower</option>
                  </select>
                </div>
              </div>

              <div class="output-summary">
                <div><span>کدک تصویر</span><strong>H.264 · yuv420p</strong></div>
                <div><span>صدا</span><strong>کپی یا AAC-LC</strong></div>
                <div><span>زیرنویس</span><strong>چسبیده روی تصویر</strong></div>
              </div>
              <div class="estimate-box hidden" id="estimate-box">
                <strong id="estimate-value">حجم تخمینی خروجی: —</strong>
                <small id="estimate-disclaimer"></small>
              </div>
            </section>
          </div>

          <aside class="settings-column">
            <section class="panel style-panel">
              <div class="panel-heading"><div class="step-number">05</div><div><h2>پیش‌نمایش زیرنویس</h2><p>فونت فارسی، حفظ استایل ASS و تنظیمات رندر</p></div><span class="panel-index">STYLE</span></div>
              <div class="subtitle-preview"><div class="preview-top"><span></span><span class="preview-live"><i></i> زنده</span></div><div class="preview-screen"><div class="film-grain"></div><span id="preview-text">سلام، این یک نمونه زیرنویس فارسی است</span></div><div class="preview-caption">پیش‌نمایش تقریبی ظاهر زیرنویس (رندر نهایی با libass)</div></div>
              <label class="field-label" for="font-name">خانواده فونت (فونت‌های شناسایی‌شده سیستم)</label>
              <select id="font-name" class="select-control"><option selected>در حال شناسایی فونت‌ها…</option></select>
              <div id="font-warning" class="warning-box hidden"></div>
              <label class="checkbox-row style-checkbox">
                <input type="checkbox" id="preserve-ass-style" checked />
                <span>حفظ استایل اصلی فایل ASS/SSA (رنگ، جایگاه، فونت و حاشیه)</span>
              </label>
              <div id="style-mode-hint" class="field-hint">برای فایل‌های SRT تنظیمات زیر اعمال می‌شود؛ برای ASS/SSA استایل اصلی حفظ می‌شود.</div>
              <div class="range-heading"><label class="field-label" for="font-size">اندازه نوشته</label><output id="font-size-value">28 px</output></div>
              <input id="font-size" type="range" min="16" max="48" value="28" />
              <div class="range-heading"><label class="field-label" for="outline">ضخامت حاشیه</label><output id="outline-value">2</output></div>
              <input id="outline" type="range" min="0" max="6" value="2" />
              <div class="range-heading"><label class="field-label" for="margin">فاصله از پایین</label><output id="margin-value">32 px</output></div>
              <input id="margin" type="range" min="0" max="100" value="32" />
              <div class="color-row">
                <label class="color-field"><span>رنگ نوشته</span><input type="color" id="text-color" value="#ffffff" /></label>
                <label class="color-field"><span>رنگ پس‌زمینه</span><input type="color" id="bg-color" value="#000000" /></label>
                <label class="checkbox-row bg-toggle"><input type="checkbox" id="bg-enabled" /><span>پس‌زمینه</span></label>
                <button type="button" class="button button-outline fs-open" id="open-fullscreen-preview">⛶ پیش‌نمایش تمام‌صفحه</button>
              </div>
              <div class="style-note" id="persian-style-note"><span>✳</span> در حال بررسی پشتیبانی HarfBuzz و FriBidi برای رندر فارسی…</div>
            </section>
            <section class="panel run-panel">
              <div class="run-head"><div><h2 class="run-title-hidden">آماده‌سازی خروجی</h2></div><div class="run-icon">↗</div></div>
              <div class="progress-wrap hidden" id="progress-wrap"><div class="progress-meta"><span id="progress-state">در حال تبدیل…</span><strong id="progress-percent">0%</strong></div><div class="progress-track"><div id="progress-bar"></div></div><div class="progress-speed" id="progress-speed">سرعت پردازش: <bdi class="ltr-value" dir="ltr">—</bdi></div></div>
              <button class="button button-primary" id="convert-button" disabled><span class="button-play">▶</span> شروع تبدیل <span class="button-arrow">←</span></button>
              <button class="button button-cancel hidden" id="cancel-button">لغو تبدیل</button>
              <button class="button button-outline add-to-queue" id="add-current-to-queue" disabled>＋ افزودن فایل فعلی به صف پردازش</button>
              <div class="run-hint" id="run-hint">برای شروع، فایل ویدئو و زیرنویس را انتخاب کن.</div>
            </section>
          </aside>
        </div>
        <footer class="page-footer"><span>SUBHARDENER / LOCAL MEDIA TOOL</span><span>ساخته‌شده برای پخش ساده‌تر، روی هر صفحه‌نمایشی.</span></footer>
      </section>

      <section class="page-content secondary-view hidden" id="queue-view">
        <div class="page-heading"><div><div class="eyebrow">PROCESS MANAGER / 02</div><h1>صف <em>پردازش</em></h1><p>چند ویدئو را اضافه کن؛ زیرنویس هم‌نام کنار هر ویدئو خودکار پیدا می‌شود و کارها یکی‌یکی با تنظیمات فعلی صفحه تبدیل اجرا می‌شوند. خروجی کنار فایل اصلی و بدون بازنویسی فایل موجود ساخته می‌شود.</p></div></div>
        <div class="panel queue-panel">
          <div class="queue-toolbar">
            <button class="button button-secondary queue-add" id="queue-add-videos">＋ افزودن ویدئوها</button>
            <button class="button button-primary queue-start" id="queue-start" disabled>▶ شروع صف</button>
            <button class="button button-outline hidden" id="queue-cancel-current">لغو کار جاری</button>
            <button class="button button-cancel queue-stop hidden" id="queue-stop">توقف صف</button>
            <button class="button button-outline" id="queue-clear-finished" disabled>پاک‌کردن تمام‌شده‌ها</button>
            <span class="queue-summary" id="queue-summary">صف خالی است.</span>
          </div>
          <div class="empty-note" id="queue-empty">هنوز کاری در صف نیست. چند ویدئو انتخاب کن یا آن‌ها را روی پنجره برنامه رها کن. برای هر کار می‌توانی زیرنویس جداگانه انتخاب کنی.</div>
          <div class="queue-list" id="queue-list"></div>
        </div>
      </section>
      <section class="page-content secondary-view hidden" id="settings-view"><div class="page-heading"><div><div class="eyebrow">APPLICATION / 03</div><h1>تنظیمات <em>برنامه</em></h1><p>وضعیت موتورهای موردنیاز، پشتیبانی فارسی (libass / HarfBuzz / FriBidi) و فونت‌ها.</p></div></div><div class="panel tool-panel"><h2>موتورهای پردازش و پشتیبانی فارسی</h2><div id="tool-details" class="tool-details">در حال بررسی…</div><button class="button button-outline" id="recheck-tools">بررسی دوباره</button></div></section>
      <div class="toast" id="toast" role="status" aria-live="polite"></div>
      <div class="fs-preview hidden" id="fs-preview" role="dialog" aria-label="پیش‌نمایش تمام‌صفحه زیرنویس">
        <video id="fs-video" class="fs-video" controls loop playsinline></video>
        <div class="fs-placeholder" id="fs-placeholder">ویدیویی انتخاب نشده است؛ این پیش‌نمایش تقریبی روی پس‌زمینه نمونه است.</div>
        <div class="fs-subtitle" id="fs-subtitle">سلام، این یک نمونه زیرنویس فارسی است</div>
        <div class="fs-controls">
          <label>اندازه <input type="range" id="fs-font-size" min="16" max="48" value="28" /></label>
          <label>فاصله از پایین <input type="range" id="fs-margin" min="0" max="100" value="32" /></label>
          <label>حاشیه <input type="range" id="fs-outline" min="0" max="6" value="2" /></label>
          <label>رنگ نوشته <input type="color" id="fs-text-color" value="#ffffff" /></label>
          <label>پس‌زمینه <input type="color" id="fs-bg-color" value="#000000" /></label>
          <label class="checkbox-row"><input type="checkbox" id="fs-bg-enabled" /><span>فعال</span></label>
          <button type="button" class="button button-outline" id="close-fullscreen-preview">بستن ✕</button>
        </div>
      </div>
    </main>
  </div>
`;

const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const toast = (message: string, isError = false) => {
  const node = $("#toast");
  if (toastTimer !== null) {
    window.clearTimeout(toastTimer);
    toastTimer = null;
  }
  node.textContent = message;
  node.classList.toggle("error", isError);
  node.classList.add("show");
  toastTimer = window.setTimeout(() => {
    node.classList.remove("show");
    toastTimer = null;
  }, 4600);
};
const escapeHtml = (value: string) =>
  value.replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char] ?? char));
const prettyDuration = (seconds: number, known = true) => {
  if (!known || !Number.isFinite(seconds) || seconds <= 0) return "نامشخص";
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}` : `${m}:${String(s).padStart(2, "0")}`;
};
const prettyBytes = (bytes: number | null) => {
  if (!bytes) return "حجم نامشخص";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(unit > 1 ? 1 : 0)} ${units[unit]}`;
};
const faNumber = (value: number) => value.toLocaleString("fa-IR");

// Approximate remaining time, smoothed with an exponential moving average so
// the displayed value does not jump around with every progress event.
// Returns null while there is not enough signal yet (first seconds, unknown
// duration, or no measurable progress).
function estimateRemainingSeconds(progress: Progress): number | null {
  if (progress.indeterminate || conversionStartedAt === null) return null;
  const duration = conversionDurationSeconds;
  const done = progress.outTimeSeconds;
  if (!(duration > 0) || !(done > 0) || done >= duration) return null;
  const elapsed = (performance.now() - conversionStartedAt) / 1000;
  if (elapsed < 4 || done < 2) return null;
  const rate = done / elapsed; // media-seconds processed per wall-second
  if (!(rate > 0) || !Number.isFinite(rate)) return null;
  const raw = (duration - done) / rate;
  smoothedEtaSeconds =
    smoothedEtaSeconds === null ? raw : smoothedEtaSeconds * 0.75 + raw * 0.25;
  return smoothedEtaSeconds;
}

function formatEtaFa(seconds: number): string {
  // Round to a sensible granularity: exact seconds would imply false precision.
  const rounded =
    seconds < 60 ? Math.max(5, Math.round(seconds / 5) * 5) : Math.round(seconds / 30) * 30;
  if (rounded < 60) return `حدود ${faNumber(rounded)} ثانیه مانده`;
  const totalMinutes = Math.round(rounded / 60);
  if (totalMinutes < 60) return `حدود ${faNumber(totalMinutes)} دقیقه مانده`;
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return minutes
    ? `حدود ${faNumber(hours)} ساعت و ${faNumber(minutes)} دقیقه مانده`
    : `حدود ${faNumber(hours)} ساعت مانده`;
}

// Renders "سرعت پردازش: 1.25x · موتور: NVENC (GPU) · حدود ۳ دقیقه مانده".
// Latin/digit runs are wrapped in <bdi dir="ltr"> so the "x" and numbers keep
// their own left-to-right order inside the Persian RTL line instead of being
// reordered by the BiDi algorithm.
function renderProgressDetails(progress: Progress): number | null {
  const speed = progress.speed && progress.speed !== "—" ? progress.speed : "—";
  const parts = [
    `سرعت پردازش: <bdi class="ltr-value" dir="ltr">${escapeHtml(speed)}</bdi>`
  ];
  if (progress.encoder) {
    parts.push(`موتور: <bdi class="ltr-value" dir="ltr">${escapeHtml(progress.encoder)}</bdi>`);
  }
  let eta: number | null = null;
  if (progress.state === "finishing" || progress.state === "completed") {
    parts.push("در حال اتمام…");
  } else {
    eta = estimateRemainingSeconds(progress);
    parts.push(eta === null ? "زمان باقی‌مانده: در حال محاسبه…" : formatEtaFa(eta));
  }
  $("#progress-speed").innerHTML = parts.join(" · ");
  return eta;
}

const baseName = (path: string) => path.split(/[\\/]/).pop() || "video";
const fileExtension = (path: string) => {
  const name = baseName(path);
  const dot = name.lastIndexOf(".");
  return dot >= 0 ? name.slice(dot + 1).toLowerCase() : "";
};

function getCurrentOutputSettings(): OutputSettings {
  return {
    container: selectedContainer,
    profile: selectedProfile,
    crf: Number(($("#crf-slider") as HTMLInputElement).value),
    preset: ($("#preset-select") as HTMLSelectElement).value as VideoPreset,
    encoderMode: ($("#encoder-mode") as HTMLSelectElement).value as EncoderMode
  };
}

function getCurrentAudioSettings(selected: number[] | null = media ? Array.from(selectedAudioIndices).sort((a, b) => a - b) : null): AudioSettings {
  return {
    selectedAudioIndices: selected,
    mode: ($("#audio-mode") as HTMLSelectElement).value as AudioMode,
    aacBitrateKbps: null,
    stereoDownmix: ($("#stereo-downmix") as HTMLInputElement).checked
  };
}

function getCurrentStyle(): SubtitleStyle {
  return {
    fontName: ($("#font-name") as HTMLSelectElement).value,
    fontSize: Number(($("#font-size") as HTMLInputElement).value),
    outline: Number(($("#outline") as HTMLInputElement).value),
    bottomMargin: Number(($("#margin") as HTMLInputElement).value),
    preserveAssStyle: ($("#preserve-ass-style") as HTMLInputElement).checked,
    textColor: ($("#text-color") as HTMLInputElement).value,
    backgroundColor: ($("#bg-enabled") as HTMLInputElement).checked ? ($("#bg-color") as HTMLInputElement).value : null,
    fontsDir: discoveredFonts?.bundledFontsDir ?? null
  };
}

function isSelectedSubtitleAss(): boolean {
  if (externalSubtitleInfo) {
    return externalSubtitleInfo.isAssOrSsa;
  }
  if (media && selectedSubtitleIndex !== null) {
    const track = media.subtitleStreams.find((t) => t.subtitleIndex === selectedSubtitleIndex);
    return track ? track.codec === "ass" || track.codec === "ssa" : false;
  }
  return false;
}

function updateStyleModeHint() {
  const preserve = ($("#preserve-ass-style") as HTMLInputElement).checked;
  const isAss = isSelectedSubtitleAss();
  const hint = $("#style-mode-hint");
  if (isAss && preserve) {
    hint.textContent = "استایل اصلی فایل ASS/SSA (فونت، رنگ، سایه و جایگاه) بدون دستکاری حفظ می‌شود.";
  } else if (isAss && !preserve) {
    hint.textContent = "حفظ استایل ASS خاموش است؛ فونت و اندازه انتخابی زیر جایگزین استایل اصلی می‌شود.";
  } else {
    hint.textContent = "برای زیرنویس متنی (SRT/VTT) فونت و تنظیمات زیر به‌همراه اصلاح جهت راست‌به‌چپ فارسی اعمال می‌شود.";
  }
}

function renderExternalSubtitleMeta() {
  const card = $("#subtitle-meta-card");
  const warn = $("#subtitle-warning");
  if (!externalSubtitleInfo || !externalSubtitle) {
    card.classList.add("hidden");
    return;
  }

  const info = externalSubtitleInfo;
  const preserve = ($("#preserve-ass-style") as HTMLInputElement).checked;
  const encLabel = info.detectedEncoding ?? "نامشخص";
  const normBadge = info.needsNormalization ? "تبدیل خودکار موقت به UTF-8" : "آماده بدون نیاز به تبدیل انکدینگ";
  const styleBadge = info.isAssOrSsa
    ? preserve
      ? `حفظ استایل اصلی ASS (${info.styleCount} استایل)`
      : "بازنویسی استایل با تنظیمات کاربر"
    : "اعمال تنظیمات ظاهر + اصلاح جهت RTL";

  card.innerHTML = `
    <div class="meta-pill-row">
      <span class="meta-pill">فایل: <strong>${escapeHtml(baseName(info.path))}</strong></span>
      <span class="meta-pill">فرمت: <strong>${escapeHtml(info.formatLabel)}</strong></span>
      <span class="meta-pill">انکدینگ: <strong>${escapeHtml(encLabel)}</strong></span>
      <span class="meta-pill">وضعیت: <strong>${escapeHtml(normBadge)}</strong></span>
      <span class="meta-pill">استایل: <strong>${escapeHtml(styleBadge)}</strong></span>
    </div>
  `;
  card.classList.remove("hidden");

  const warnings = [...info.warnings];
  if (info.isAssOrSsa && info.referencedFonts.length > 0 && discoveredFonts) {
    const installedLower = new Set(discoveredFonts.fonts.map((f) => f.family.toLowerCase()));
    const missing = info.referencedFonts.filter((rf) => !installedLower.has(rf.toLowerCase()));
    if (missing.length > 0) {
      warnings.push(
        `فونت(های) استفاده‌شده در فایل ASS روی سیستم پیدا نشدند (${missing.join("، ")})؛ موتور libass از فونت جایگزین استفاده خواهد کرد.`
      );
    }
  }

  if (warnings.length > 0) {
    warn.textContent = warnings.join(" ");
    warn.classList.remove("hidden");
  } else {
    warn.classList.add("hidden");
  }
}

async function refreshSizeEstimate() {
  const box = $("#estimate-box");
  if (!media) {
    box.classList.add("hidden");
    return;
  }
  try {
    const est = await invoke<SizeEstimate>("estimate_output_size", {
      inputPath: media.path,
      outputSettings: getCurrentOutputSettings(),
      audioSettings: getCurrentAudioSettings()
    });
    box.classList.remove("hidden");
    if (est.estimatedBytes && est.minBytes && est.maxBytes) {
      $("#estimate-value").textContent = `حجم تخمینی خروجی: حدود ${prettyBytes(est.estimatedBytes)} (بازه ${prettyBytes(est.minBytes)} تا ${prettyBytes(est.maxBytes)})`;
    } else {
      $("#estimate-value").textContent = "حجم تخمینی خروجی: قابل محاسبه نیست (مدت‌زمان نامشخص یا تنظیمات ناسازگار)";
    }
    $("#estimate-disclaimer").textContent = est.disclaimer;
  } catch {
    box.classList.add("hidden");
  }
}

function scheduleSizeEstimate() {
  if (estimateTimer !== null) {
    window.clearTimeout(estimateTimer);
  }
  estimateTimer = window.setTimeout(() => {
    estimateTimer = null;
    void refreshSizeEstimate();
  }, 150);
}

function renderAudioOptions() {
  const list = $("#audio-list");
  const empty = $("#audio-empty");
  if (!media) {
    list.classList.add("hidden");
    empty.classList.remove("hidden");
    empty.textContent = "ابتدا یک ویدئو انتخاب کن تا ترک‌های صوتی آن شناسایی شوند.";
    return;
  }
  if (!media.audioStreams.length) {
    list.classList.add("hidden");
    empty.classList.remove("hidden");
    empty.textContent = "این فایل هیچ ترک صوتی ندارد؛ ویدئو بدون صدا تبدیل می‌شود.";
    return;
  }
  empty.classList.add("hidden");
  list.classList.remove("hidden");
  list.innerHTML = media.audioStreams
    .map((track) => {
      const checked = selectedAudioIndices.has(track.audioIndex);
      const title = track.title || track.language || `ترک صوتی ${track.audioIndex + 1}`;
      const ch = track.channelLayout || (track.channels ? `${track.channels}ch` : "?");
      const br = track.bitRate ? ` · ${Math.round(track.bitRate / 1000)} kbps` : "";
      const detail = `Stream #${track.globalIndex} · ${track.codec.toUpperCase()} · ${ch}${track.language ? ` · ${track.language}` : ""}${br}`;
      return `<label class="audio-option ${checked ? "selected" : ""}"><input type="checkbox" data-audio-index="${track.audioIndex}" ${checked ? "checked" : ""} /><span class="subtitle-option-main"><strong>${escapeHtml(title)}${track.isDefault ? " (پیش‌فرض)" : ""}</strong><small>${escapeHtml(detail)}</small></span><span class="track-tag">${escapeHtml(track.codec.toUpperCase())}</span></label>`;
    })
    .join("");

  list.querySelectorAll<HTMLInputElement>("[data-audio-index]").forEach((cb) => {
    cb.addEventListener("change", () => {
      const idx = Number(cb.dataset.audioIndex);
      if (cb.checked) selectedAudioIndices.add(idx);
      else selectedAudioIndices.delete(idx);
      renderAudioOptions();
      void refreshSizeEstimate();
    });
  });
}

function renderSubtitleOptions() {
  const list = $("#subtitle-list");
  const empty = $("#subtitle-empty");
  if (!media) {
    list.classList.add("hidden");
    empty.classList.remove("hidden");
    empty.textContent = "ابتدا یک ویدئو انتخاب کن تا ترک‌های زیرنویس آن بررسی شوند.";
    return;
  }
  if (!media.subtitleStreams.length) {
    list.classList.add("hidden");
    empty.classList.remove("hidden");
    empty.textContent = "در این ویدئو ترک زیرنویس داخلی پیدا نشد؛ می‌توانی فایل خارجی اضافه کنی.";
    return;
  }
  empty.classList.add("hidden");
  list.classList.remove("hidden");
  list.innerHTML = media.subtitleStreams
    .map((track) => {
      const title = track.title || track.language || `ترک ${track.subtitleIndex + 1}`;
      const detail = `Stream #${track.globalIndex} · ${track.codec}${track.language ? ` · ${track.language}` : ""}`;
      const isSelected = selectedSubtitleIndex === track.subtitleIndex && !externalSubtitle;
      const unavailable = !track.supported;
      const reason = track.unsupportedReason || "در این نسخه پشتیبانی نمی‌شود (زیرنویس تصویری)";
      return `<button class="subtitle-option ${isSelected ? "selected" : ""} ${unavailable ? "unsupported" : ""}" data-sub-index="${track.subtitleIndex}" ${unavailable ? "disabled" : ""}><span class="radio-dot"></span><span class="subtitle-option-main"><strong>${escapeHtml(title)}</strong><small>${escapeHtml(detail)}${unavailable ? ` · ${escapeHtml(reason)}` : ""}</small></span><span class="track-tag">${escapeHtml(track.codec.toUpperCase())}</span></button>`;
    })
    .join("");
  list.querySelectorAll<HTMLButtonElement>("[data-sub-index]").forEach((button) => {
    button.addEventListener("click", () => {
      selectedSubtitleIndex = Number(button.dataset.subIndex);
      externalSubtitle = null;
      externalSubtitleInfo = null;
      $("#external-label").textContent = "فایل SRT، ASS، SSA یا VTT را اضافه کن.";
      $("#subtitle-meta-card").classList.add("hidden");
      $("#subtitle-warning").classList.add("hidden");
      $("#clear-external").classList.add("hidden");
      renderSubtitleOptions();
      updateStyleModeHint();
      refreshReadyState();
    });
  });
}

function refreshMediaCard() {
  const card = $("#media-card");
  const facts = $("#media-facts");
  if (!media) {
    $("#video-dropzone").classList.remove("hidden");
    card.classList.add("hidden");
    facts.classList.add("hidden");
    return;
  }
  $("#video-dropzone").classList.add("hidden");
  card.classList.remove("hidden");
  facts.classList.remove("hidden");
  $("#media-name").textContent = media.fileName;
  const fpsPart = media.fps ? ` · ${media.fps.toFixed(2).replace(/\.00$/, "")} fps` : "";
  const rotPart = media.rotation ? ` · چرخش ${media.rotation}°` : "";
  $("#media-meta").textContent = `${media.width ?? "?"} × ${media.height ?? "?"}${fpsPart} · ${media.videoCodec ?? "codec نامشخص"}${rotPart}`;
  facts.innerHTML = `<span><b>${prettyDuration(media.durationSeconds, media.durationKnown)}</b><small>مدت</small></span><span><b>${prettyBytes(media.sizeBytes)}</b><small>حجم</small></span><span><b>${media.audioStreams.length}</b><small>ترک صوتی</small></span><span><b>${media.subtitleStreams.length}</b><small>زیرنویس داخلی</small></span>`;
}

function refreshReadyState() {
  const hasSubtitle = externalSubtitle !== null || selectedSubtitleIndex !== null;
  const engineUnsupported = persianCaps?.persianRenderingStatus === "unsupported";
  const ready = !!media && hasSubtitle && !busy && !engineUnsupported;
  $("#convert-button").toggleAttribute("disabled", !ready);
  $("#add-current-to-queue").toggleAttribute("disabled", !(media && hasSubtitle) || queueRunning);
  $("#run-hint").textContent = engineUnsupported
    ? "پشتیبانی رندر فارسی در FFmpeg/libass ناقص است؛ ابتدا جزئیات را در بخش تنظیمات بررسی کن."
    : !media
      ? "ابتدا یک فایل ویدئو انتخاب کن."
      : !hasSubtitle
        ? "حالا یک ترک متنی داخلی یا فایل زیرنویس خارجی انتخاب کن."
        : "همه‌چیز آماده است؛ خروجی در یک فایل جدید و بدون بازنویسی فایل‌های موجود ذخیره می‌شود.";
}

async function loadVideoPath(selected: string) {
  try {
    const result = await invoke<MediaInfo>("probe_media", { inputPath: selected });
    media = result;
    selectedSubtitleIndex = result.subtitleStreams.find((track) => track.supported)?.subtitleIndex ?? null;
    selectedAudioIndices = new Set(result.audioStreams.map((a) => a.audioIndex));
    externalSubtitle = null;
    externalSubtitleInfo = null;
    $("#external-label").textContent = "فایل SRT، ASS، SSA یا VTT را اضافه کن.";
    $("#subtitle-meta-card").classList.add("hidden");
    $("#subtitle-warning").classList.add("hidden");
    $("#clear-external").classList.add("hidden");
    refreshMediaCard();
    renderSubtitleOptions();
    renderAudioOptions();
    updateStyleModeHint();
    refreshReadyState();
    void refreshSizeEstimate();
    toast("ویدئو با موفقیت تحلیل شد.");
  } catch (error) {
    toast(String(error), true);
  }
}

async function selectVideo() {
  const selected = await open({
    multiple: false,
    directory: false,
    title: "انتخاب فایل ویدئو",
    filters: [{ name: "Video", extensions: Array.from(VIDEO_EXTENSIONS) }]
  });
  if (typeof selected !== "string") return;
  await loadVideoPath(selected);
}

async function loadExternalSubtitlePath(selected: string) {
  try {
    const check = await invoke<ExternalSubtitleCheck>("inspect_external_subtitle", { subtitlePath: selected });
    const warn = $("#subtitle-warning");
    if (!check.supported) {
      externalSubtitle = null;
      externalSubtitleInfo = null;
      $("#subtitle-meta-card").classList.add("hidden");
      warn.textContent = check.message;
      warn.classList.remove("hidden");
      $("#clear-external").classList.add("hidden");
      renderSubtitleOptions();
      updateStyleModeHint();
      refreshReadyState();
      toast(check.message, true);
      return;
    }
    externalSubtitle = selected;
    externalSubtitleInfo = check;
    selectedSubtitleIndex = null;
    $("#external-label").textContent = `${baseName(selected)} (${check.formatLabel}${check.detectedEncoding ? ` · ${check.detectedEncoding}` : ""})`;
    $("#clear-external").classList.remove("hidden");
    renderSubtitleOptions();
    renderExternalSubtitleMeta();
    updateStyleModeHint();
    refreshReadyState();
    toast("زیرنویس خارجی معتبر انتخاب شد.");
  } catch (error) {
    toast(String(error), true);
  }
}

async function selectExternalSubtitle() {
  const selected = await open({
    multiple: false,
    directory: false,
    title: "انتخاب فایل زیرنویس",
    filters: [{ name: "Subtitle", extensions: Array.from(SUBTITLE_EXTENSIONS) }]
  });
  if (typeof selected !== "string") return;
  await loadExternalSubtitlePath(selected);
}

async function handleDroppedPaths(paths: string[]) {
  if (!paths.length) return;
  const videoPaths = paths.filter((p) => VIDEO_EXTENSIONS.has(fileExtension(p)));
  const subtitlePaths = paths.filter((p) => SUBTITLE_EXTENSIONS.has(fileExtension(p)));
  const queueViewVisible = !$("#queue-view").classList.contains("hidden");
  if (videoPaths.length > 1 || (queueViewVisible && videoPaths.length >= 1) || (busy && videoPaths.length >= 1)) {
    showView("queue");
    await addVideosToQueue(videoPaths, subtitlePaths);
    return;
  }
  if (busy) return;
  const videoPath = videoPaths[0];
  const subPath = subtitlePaths[0];

  if (!videoPath && !subPath) {
    toast("فرمت فایل رهاشده پشتیبانی نمی‌شود (ویدیو یا زیرنویس معتبر انتخاب کن).", true);
    return;
  }
  if (videoPath) {
    await loadVideoPath(videoPath);
  }
  if (subPath) {
    await loadExternalSubtitlePath(subPath);
  }
}

async function beginConversion() {
  if (!media || busy) return;
  const subtitleSource: SubtitleSource | null = externalSubtitle
    ? { kind: "external", subtitlePath: externalSubtitle }
    : selectedSubtitleIndex !== null
      ? { kind: "embedded", subtitleIndex: selectedSubtitleIndex }
      : null;
  if (!subtitleSource) return;

  const stem = baseName(media.path).replace(/\.[^.]+$/, "");
  const ext = selectedContainer;
  const destination = await save({
    title: "ذخیره ویدئوی HardSub",
    defaultPath: `${stem}-hardsub.${ext}`,
    filters:
      ext === "mkv"
        ? [{ name: "MKV Video", extensions: ["mkv"] }]
        : [{ name: "MP4 Video", extensions: ["mp4"] }]
  });
  if (!destination) return;

  busy = true;
  conversionStartedAt = performance.now();
  conversionDurationSeconds = media.durationKnown ? media.durationSeconds : 0;
  smoothedEtaSeconds = null;
  refreshReadyState();
  $("#progress-wrap").classList.remove("hidden");
  $("#cancel-button").classList.remove("hidden");
  $("#convert-button").classList.add("busy-button");
  $("#progress-state").textContent = "در حال آماده‌سازی…";
  $("#progress-percent").textContent = "0%";
  const bar = $("#progress-bar");
  bar.classList.remove("indeterminate");
  bar.style.width = "0%";
  $("#progress-speed").innerHTML =
    'سرعت پردازش: <bdi class="ltr-value" dir="ltr">—</bdi> · زمان باقی‌مانده: در حال محاسبه…';

  try {
    await invoke("start_conversion", {
      request: {
        inputPath: media.path,
        outputPath: destination,
        subtitleSource,
        style: getCurrentStyle(),
        outputSettings: getCurrentOutputSettings(),
        audioSettings: getCurrentAudioSettings()
      }
    });
    toast("تبدیل با موفقیت پایان یافت.");
  } catch (error) {
    toast(String(error), true);
  } finally {
    busy = false;
    conversionStartedAt = null;
    smoothedEtaSeconds = null;
    $("#cancel-button").classList.add("hidden");
    $("#convert-button").classList.remove("busy-button");
    renderQueue();
  }
}

// ---------- Multi-file queue (Phase 5) ----------
// Frontend orchestration over the existing single-conversion command: the Rust
// backend still runs one FFmpeg at a time (busy guard), never overwrites an
// existing output, and emits the same progress/finished events.

const pathDirAndStem = (path: string) => {
  const sepIndex = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  const dir = sepIndex >= 0 ? path.slice(0, sepIndex + 1) : "";
  const name = sepIndex >= 0 ? path.slice(sepIndex + 1) : path;
  const dot = name.lastIndexOf(".");
  return { dir, stem: dot > 0 ? name.slice(0, dot) : name };
};

function uniqueQueueOutputPath(inputPath: string, container: OutputContainer): string {
  const { dir, stem } = pathDirAndStem(inputPath);
  const taken = new Set(queueJobs.map((job) => job.outputPath.toLowerCase()));
  let candidate = `${dir}${stem}-hardsub.${container}`;
  for (let n = 2; taken.has(candidate.toLowerCase()); n++) {
    candidate = `${dir}${stem}-hardsub-${n}.${container}`;
  }
  return candidate;
}

async function findAutoSubtitle(
  inputPath: string,
  info: MediaInfo,
  droppedSubtitles: string[]
): Promise<{ source: SubtitleSource | null; label: string }> {
  const { dir, stem } = pathDirAndStem(inputPath);
  const stemLower = stem.toLowerCase();
  const matchesStem = (path: string) => {
    const subStem = pathDirAndStem(path).stem.toLowerCase();
    return subStem === stemLower || subStem.startsWith(`${stemLower}.`);
  };
  const candidates = [
    ...droppedSubtitles.filter(matchesStem),
    ...["srt", "ass", "ssa", "vtt"].flatMap((ext) => [
      `${dir}${stem}.${ext}`,
      `${dir}${stem}.fa.${ext}`,
      `${dir}${stem}.per.${ext}`
    ])
  ];
  for (const candidate of candidates) {
    try {
      const check = await invoke<ExternalSubtitleCheck>("inspect_external_subtitle", {
        subtitlePath: candidate
      });
      if (check.supported) {
        return {
          source: { kind: "external", subtitlePath: candidate },
          label: `زیرنویس خارجی: ${baseName(candidate)}`
        };
      }
    } catch {
      // No same-basename subtitle at this candidate path; try the next one.
    }
  }
  const embedded = info.subtitleStreams.find((track) => track.supported);
  if (embedded) {
    const title = embedded.title || embedded.language || `ترک ${embedded.subtitleIndex + 1}`;
    return {
      source: { kind: "embedded", subtitleIndex: embedded.subtitleIndex },
      label: `زیرنویس داخلی: ${title} (${embedded.codec.toUpperCase()})`
    };
  }
  return { source: null, label: "زیرنویسی پیدا نشد — دستی انتخاب کن" };
}

function enqueueJob(job: Omit<QueueJob, "id" | "status" | "progress" | "indeterminate" | "error">) {
  queueJobs.push({ ...job, id: nextQueueJobId++, status: "queued", progress: 0, indeterminate: false, error: null });
}

async function addVideosToQueue(paths: string[], droppedSubtitles: string[] = []) {
  const videos = paths.filter((path) => VIDEO_EXTENSIONS.has(fileExtension(path)));
  if (!videos.length) return;
  let added = 0;
  let skipped = 0;
  for (const inputPath of videos) {
    if (queueJobs.some((job) => job.inputPath === inputPath && (job.status === "queued" || job.status === "running"))) {
      skipped++;
      continue;
    }
    try {
      const info = await invoke<MediaInfo>("probe_media", { inputPath });
      const subtitle = await findAutoSubtitle(inputPath, info, droppedSubtitles);
      const outputSettings = getCurrentOutputSettings();
      enqueueJob({
        inputPath,
        fileName: info.fileName,
        subtitleSource: subtitle.source,
        subtitleLabel: subtitle.label,
        outputPath: uniqueQueueOutputPath(inputPath, outputSettings.container),
        style: getCurrentStyle(),
        outputSettings,
        durationSeconds: info.durationKnown ? info.durationSeconds : 0,
        audioSettings: getCurrentAudioSettings(info.audioStreams.map((a) => a.audioIndex))
      });
      added++;
    } catch (error) {
      skipped++;
      toast(`«${baseName(inputPath)}» به صف اضافه نشد: ${String(error)}`, true);
    }
  }
  renderQueue();
  if (added) toast(`${added} کار به صف پردازش اضافه شد.${skipped ? ` ${skipped} مورد رد شد.` : ""}`);
}

async function addCurrentToQueue() {
  if (!media || queueRunning) return;
  const subtitleSource: SubtitleSource | null = externalSubtitle
    ? { kind: "external", subtitlePath: externalSubtitle }
    : selectedSubtitleIndex !== null
      ? { kind: "embedded", subtitleIndex: selectedSubtitleIndex }
      : null;
  if (!subtitleSource) return;
  const outputSettings = getCurrentOutputSettings();
  enqueueJob({
    inputPath: media.path,
    fileName: media.fileName,
    subtitleSource,
    subtitleLabel: externalSubtitle
      ? `زیرنویس خارجی: ${baseName(externalSubtitle)}`
      : `زیرنویس داخلی: ترک ${(selectedSubtitleIndex ?? 0) + 1}`,
    outputPath: uniqueQueueOutputPath(media.path, outputSettings.container),
    style: getCurrentStyle(),
    outputSettings,
    durationSeconds: media.durationKnown ? media.durationSeconds : 0,
    audioSettings: getCurrentAudioSettings()
  });
  renderQueue();
  toast("فایل فعلی با تنظیمات انتخاب‌شده به صف پردازش اضافه شد.");
  showView("queue");
}

async function chooseQueueJobSubtitle(job: QueueJob) {
  const selected = await open({
    multiple: false,
    directory: false,
    title: `انتخاب زیرنویس برای ${job.fileName}`,
    filters: [{ name: "Subtitle", extensions: Array.from(SUBTITLE_EXTENSIONS) }]
  });
  if (typeof selected !== "string") return;
  try {
    const check = await invoke<ExternalSubtitleCheck>("inspect_external_subtitle", { subtitlePath: selected });
    if (!check.supported) {
      toast(check.message, true);
      return;
    }
    job.subtitleSource = { kind: "external", subtitlePath: selected };
    job.subtitleLabel = `زیرنویس خارجی: ${baseName(selected)}`;
    if (job.status === "failed" || job.status === "cancelled") {
      job.status = "queued";
      job.error = null;
      job.progress = 0;
    }
    renderQueue();
  } catch (error) {
    toast(String(error), true);
  }
}

function renderQueue() {
  const list = $("#queue-list");
  const empty = $("#queue-empty");
  empty.classList.toggle("hidden", queueJobs.length > 0);

  const counts = { queued: 0, running: 0, done: 0, failed: 0, cancelled: 0 };
  for (const job of queueJobs) counts[job.status]++;
  $("#queue-summary").textContent = queueJobs.length
    ? `${counts.queued} در صف · ${counts.running} در حال تبدیل · ${counts.done} انجام‌شده · ${counts.failed + counts.cancelled} ناموفق/لغوشده`
    : "صف خالی است.";

  const badge = $("#queue-badge");
  const pending = counts.queued + counts.running;
  badge.textContent = String(pending);
  badge.classList.toggle("hidden", pending === 0);

  const engineUnsupported = persianCaps?.persianRenderingStatus === "unsupported";
  const hasRunnable = queueJobs.some((job) => job.status === "queued" && job.subtitleSource);
  ($("#queue-start") as HTMLButtonElement).disabled = queueRunning || busy || !hasRunnable || engineUnsupported;
  $("#queue-start").classList.toggle("hidden", queueRunning);
  $("#queue-cancel-current").classList.toggle("hidden", !queueRunning);
  $("#queue-stop").classList.toggle("hidden", !queueRunning);
  ($("#queue-clear-finished") as HTMLButtonElement).disabled = !queueJobs.some(
    (job) => job.status === "done" || job.status === "failed" || job.status === "cancelled"
  );

  list.innerHTML = queueJobs
    .map((job) => {
      const percent = job.status === "done" ? 100 : Math.round(job.progress);
      const showBar = job.status === "running" || job.status === "done";
      const needsSubtitle = job.status === "queued" && !job.subtitleSource;
      return `<div class="queue-job status-${job.status}" data-job-id="${job.id}">
        <div class="queue-job-main">
          <strong dir="ltr">${escapeHtml(job.fileName)}</strong>
          <small class="queue-job-subtitle ${needsSubtitle ? "needs-subtitle" : ""}">${escapeHtml(job.subtitleLabel)}</small>
          <small class="queue-job-output" dir="ltr">خروجی: ${escapeHtml(baseName(job.outputPath))}</small>
          ${job.error ? `<small class="queue-job-error">${escapeHtml(job.error)}</small>` : ""}
          ${showBar ? `<div class="progress-track queue-progress"><div class="queue-progress-bar ${job.indeterminate && job.status === "running" ? "indeterminate" : ""}" style="width:${job.indeterminate && job.status === "running" ? 35 : percent}%"></div></div>` : ""}
        </div>
        <span class="queue-status">${QUEUE_STATUS_LABELS[job.status]}${job.status === "running" && !job.indeterminate ? ` · ${percent}%` : ""}</span>
        <div class="queue-job-actions">
          ${job.status !== "running" && job.status !== "done" ? `<button class="button button-outline queue-job-subtitle-btn" data-queue-subtitle="${job.id}">زیرنویس…</button>` : ""}
          ${job.status === "failed" || job.status === "cancelled" ? `<button class="button button-outline" data-queue-retry="${job.id}">تلاش دوباره</button>` : ""}
          ${job.status !== "running" ? `<button class="icon-button queue-job-remove" data-queue-remove="${job.id}" title="حذف از صف">×</button>` : ""}
        </div>
      </div>`;
    })
    .join("");

  list.querySelectorAll<HTMLButtonElement>("[data-queue-remove]").forEach((button) =>
    button.addEventListener("click", () => {
      queueJobs = queueJobs.filter((job) => job.id !== Number(button.dataset.queueRemove));
      renderQueue();
    })
  );
  list.querySelectorAll<HTMLButtonElement>("[data-queue-retry]").forEach((button) =>
    button.addEventListener("click", () => {
      const job = queueJobs.find((item) => item.id === Number(button.dataset.queueRetry));
      if (job) {
        job.status = "queued";
        job.error = null;
        job.progress = 0;
        renderQueue();
      }
    })
  );
  list.querySelectorAll<HTMLButtonElement>("[data-queue-subtitle]").forEach((button) =>
    button.addEventListener("click", () => {
      const job = queueJobs.find((item) => item.id === Number(button.dataset.queueSubtitle));
      if (job) void chooseQueueJobSubtitle(job);
    })
  );
  refreshReadyState();
}

async function runQueueJob(job: QueueJob) {
  job.status = "running";
  job.progress = 0;
  job.indeterminate = false;
  job.error = null;
  runningQueueJob = job;
  queueCancelCurrentRequested = false;
  renderQueue();

  // The backend refuses to overwrite an existing output; if the derived name
  // is taken on disk, step to the next free suffix instead of failing the job.
  for (let attempt = 0; attempt < 50; attempt++) {
    // ETA is per job: restart the clock and use this file's duration so the
    // estimate never carries over from the previous queue job.
    conversionStartedAt = performance.now();
    conversionDurationSeconds = job.durationSeconds;
    smoothedEtaSeconds = null;
    try {
      await invoke("start_conversion", {
        request: {
          inputPath: job.inputPath,
          outputPath: job.outputPath,
          subtitleSource: job.subtitleSource,
          style: job.style,
          outputSettings: job.outputSettings,
          audioSettings: job.audioSettings
        }
      });
      job.status = "done";
      job.progress = 100;
      job.indeterminate = false;
      break;
    } catch (error) {
      const message = String(error);
      if (!queueCancelCurrentRequested && message.includes("فایل خروجی از قبل وجود دارد")) {
        const { dir, stem } = pathDirAndStem(job.inputPath);
        job.outputPath = `${dir}${stem}-hardsub-${attempt + 2}.${job.outputSettings.container}`;
        renderQueue();
        continue;
      }
      if (queueCancelCurrentRequested || message.includes("لغو")) {
        job.status = "cancelled";
      } else {
        job.status = "failed";
        job.error = message;
      }
      break;
    }
  }
  runningQueueJob = null;
  conversionStartedAt = null;
  smoothedEtaSeconds = null;
  renderQueue();
}

async function startQueue() {
  if (queueRunning || busy) return;
  queueRunning = true;
  queueStopRequested = false;
  busy = true;
  renderQueue();
  try {
    while (!queueStopRequested) {
      const next = queueJobs.find((job) => job.status === "queued" && job.subtitleSource);
      if (!next) break;
      await runQueueJob(next); // a failed/cancelled job never stops the rest
    }
  } finally {
    queueRunning = false;
    busy = false;
    runningQueueJob = null;
    renderQueue();
    const done = queueJobs.filter((job) => job.status === "done").length;
    const failed = queueJobs.filter((job) => job.status === "failed").length;
    if (done || failed) toast(`صف تمام شد: ${done} انجام‌شده${failed ? `، ${failed} ناموفق` : ""}.`, failed > 0 && done === 0);
  }
}

function showView(view: string) {
  document.querySelectorAll(".nav-item").forEach((item) => {
    item.classList.toggle("active", (item as HTMLElement).dataset.view === view);
  });
  $("#convert-view").classList.toggle("hidden", view !== "convert");
  $("#queue-view").classList.toggle("hidden", view !== "queue");
  $("#settings-view").classList.toggle("hidden", view !== "settings");
}

function updatePreview() {
  const font = ($("#font-name") as HTMLSelectElement).value;
  const size = Number(($("#font-size") as HTMLInputElement).value);
  const outline = Number(($("#outline") as HTMLInputElement).value);
  const margin = Number(($("#margin") as HTMLInputElement).value);
  $("#font-size-value").textContent = `${size} px`;
  $("#outline-value").textContent = String(outline);
  $("#margin-value").textContent = `${margin} px`;
  const preview = $("#preview-text");
  preview.style.fontFamily = `"${font}", "Tahoma", sans-serif`;
  preview.style.fontSize = `${Math.max(14, size * 0.55)}px`;
  preview.style.textShadow = `0 2px ${Math.max(1, outline)}px #000, 1px 1px #000, -1px -1px #000`;
  preview.style.bottom = `${Math.max(8, margin / 4)}px`;
  const textColor = ($("#text-color") as HTMLInputElement).value;
  const bgEnabled = ($("#bg-enabled") as HTMLInputElement).checked;
  const bgColor = ($("#bg-color") as HTMLInputElement).value;
  preview.style.color = textColor;
  preview.style.background = bgEnabled ? bgColor : "transparent";
  preview.style.padding = bgEnabled ? "2px 10px" : "0";
  preview.style.borderRadius = bgEnabled ? "6px" : "0";

  // Sync fullscreen controls + proportionally scaled overlay (libass default PlayResY=288)
  const setVal = (sel: string, v: string) => {
    const el = $(sel) as HTMLInputElement;
    if (el.value !== v) el.value = v;
  };
  setVal("#fs-font-size", String(size));
  setVal("#fs-margin", String(margin));
  setVal("#fs-outline", String(outline));
  setVal("#fs-text-color", textColor);
  setVal("#fs-bg-color", bgColor);
  ($("#fs-bg-enabled") as HTMLInputElement).checked = bgEnabled;

  const video = $("#fs-video") as HTMLVideoElement;
  const refHeight = video.clientHeight > 0 ? video.clientHeight : window.innerHeight || 720;
  const libassScale = refHeight / 288;

  const fs = $("#fs-subtitle");
  fs.style.fontFamily = `"${font}", "Tahoma", sans-serif`;
  fs.style.fontSize = `${Math.max(14, Math.round(size * libassScale * 0.72))}px`;
  fs.style.bottom = `${Math.max(12, Math.round(margin * libassScale))}px`;
  fs.style.color = textColor;
  fs.style.background = bgEnabled ? bgColor : "transparent";
  fs.style.padding = bgEnabled ? "4px 18px" : "0";
  fs.style.borderRadius = bgEnabled ? "8px" : "0";
  const scaledOutline = Math.max(1, Math.round(outline * (libassScale * 0.6)));
  fs.style.textShadow = bgEnabled
    ? "none"
    : `0 2px ${scaledOutline}px #000, 1px 1px #000, -1px -1px #000`;
}

function openFullscreenPreview() {
  const modal = $("#fs-preview");
  const video = $("#fs-video") as HTMLVideoElement;
  const placeholder = $("#fs-placeholder");
  modal.classList.remove("hidden");
  if (media?.path) {
    try {
      video.src = convertFileSrc(media.path);
      placeholder.classList.add("hidden");
      video.classList.remove("hidden");
      void video.play().catch(() => undefined);
    } catch {
      video.removeAttribute("src");
      video.classList.add("hidden");
      placeholder.textContent = "پخش مستقیم این فایل در پیش‌نمایش مرورگر پشتیبانی نمی‌شود؛ پیش‌نمایش تقریبی روی پس‌زمینه نمونه نمایش داده می‌شود.";
      placeholder.classList.remove("hidden");
    }
  } else {
    video.removeAttribute("src");
    video.classList.add("hidden");
    placeholder.textContent = "ویدیویی انتخاب نشده است؛ این پیش‌نمایش تقریبی روی پس‌زمینه نمونه است.";
    placeholder.classList.remove("hidden");
  }
  updatePreview();
  void modal.requestFullscreen?.().catch(() => undefined);
}

function closeFullscreenPreview() {
  const modal = $("#fs-preview");
  const video = $("#fs-video") as HTMLVideoElement;
  video.pause();
  modal.classList.add("hidden");
  if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
}

async function refreshFonts() {
  const select = $("#font-name") as HTMLSelectElement;
  const warn = $("#font-warning");
  try {
    const result = await invoke<FontDiscoveryResult>("discover_fonts");
    discoveredFonts = result;
    const persianFonts = result.fonts.filter((f) => f.persianCapable);
    const listToShow = persianFonts.length > 0 ? persianFonts : result.fonts;

    if (listToShow.length === 0) {
      select.innerHTML = `<option value="Tahoma">Tahoma (پیش‌فرض — در سیستم تأیید نشد)</option>`;
    } else {
      select.innerHTML = listToShow
        .map((f) => {
          const badge = f.recommended ? " ★ فارسی پیشنهادی" : f.persianCapable ? " · فارسی" : "";
          const isDefault = result.defaultFont && f.family.toLowerCase() === result.defaultFont.toLowerCase();
          return `<option value="${escapeHtml(f.family)}" ${isDefault ? "selected" : ""}>${escapeHtml(f.family)}${badge}</option>`;
        })
        .join("");
    }

    if (result.warningFa) {
      warn.textContent = result.warningFa;
      warn.classList.remove("hidden");
    } else {
      warn.classList.add("hidden");
    }
    updatePreview();
    renderExternalSubtitleMeta();
  } catch {
    select.innerHTML = `<option selected>Tahoma</option><option>Vazirmatn</option><option>Arial</option>`;
    updatePreview();
  }
}

async function refreshTools() {
  try {
    const [tools, caps] = await Promise.all([
      invoke<ToolStatus>("check_tools"),
      invoke<PersianRenderingCapabilities>("check_persian_capabilities")
    ]);
    persianCaps = caps;

    const status = $("#engine-status");
    const isConfirmed = caps.persianRenderingStatus === "confirmed" && tools.ffprobeAvailable;
    const isUnsupported = caps.persianRenderingStatus === "unsupported" || !tools.ffprobeAvailable;
    const ledClass = isConfirmed ? "online" : isUnsupported ? "offline" : "";
    const statusLabel = isConfirmed
      ? "موتور فارسی تأیید شد"
      : isUnsupported
        ? "موتور فارسی ناقص"
        : "موتور آماده (نیاز به بررسی)";
    status.innerHTML = `<span class="status-led ${ledClass}"></span>${statusLabel}`;

    const banner = $("#persian-capability-banner");
    if (caps.persianRenderingStatus === "unsupported") {
      banner.className = "info-banner error";
      banner.textContent = `${caps.summaryFa} ${caps.warningsFa.join(" ")}`;
    } else if (caps.persianRenderingStatus === "unconfirmed") {
      banner.className = "info-banner warn";
      banner.textContent = `${caps.summaryFa} ${caps.warningsFa.join(" ")}`;
    } else {
      banner.className = "info-banner hidden";
    }

    const styleNote = $("#persian-style-note");
    styleNote.innerHTML =
      caps.persianRenderingStatus === "confirmed"
        ? `<span>✓</span> ${escapeHtml(caps.summaryFa)}`
        : `<span>⚠</span> ${escapeHtml(caps.summaryFa)}`;

    const boolBadge = (val: boolean | null, yesText: string, noText: string, unknownText = "تأیید نشد") => {
      if (val === true) return `<strong class="ok">${escapeHtml(yesText)}</strong>`;
      if (val === false) return `<strong class="bad">${escapeHtml(noText)}</strong>`;
      return `<strong class="warn">${escapeHtml(unknownText)}</strong>`;
    };

    $("#tool-details").innerHTML = `
      <div class="tool-line"><span>FFmpeg</span><strong class="${caps.ffmpegAvailable ? "ok" : "bad"}">${caps.ffmpegVersion ? escapeHtml(caps.ffmpegVersion) : "پیدا نشد"}</strong></div>
      <div class="tool-line"><span>FFprobe</span><strong class="${caps.ffprobeAvailable ? "ok" : "bad"}">${caps.ffprobeVersion ? escapeHtml(caps.ffprobeVersion) : "پیدا نشد"}</strong></div>
      <div class="tool-line"><span>فیلتر subtitles</span>${boolBadge(caps.subtitlesFilterAvailable, "موجود", "موجود نیست")}</div>
      <div class="tool-line"><span>libass</span>${boolBadge(caps.libassAvailable, caps.libassVersion ? `فعال (${caps.libassVersion})` : "فعال", "غیرفعال")}</div>
      <div class="tool-line"><span>HarfBuzz (اتصال حروف فارسی)</span>${boolBadge(caps.harfbuzzAvailable, caps.harfbuzzVersion || "فعال", "غیرفعال")}</div>
      <div class="tool-line"><span>FriBidi (جهت راست‌به‌چپ)</span>${boolBadge(caps.fribidiAvailable, caps.fribidiVersion || "فعال", "غیرفعال")}</div>
      <div class="tool-line"><span>موتور فونت (Font Provider)</span><strong class="${caps.fontProvider ? "ok" : "warn"}">${escapeHtml(caps.fontProvider || (caps.fontconfigInFfmpegBuild ? "fontconfig (build)" : "نامشخص"))}</strong></div>
      <div class="tool-line"><span>وضعیت رندر فارسی</span><strong class="${isConfirmed ? "ok" : isUnsupported ? "bad" : "warn"}">${escapeHtml(caps.summaryFa)}</strong></div>
      ${caps.warningsFa.length ? `<div class="warning-box">${caps.warningsFa.map(escapeHtml).join("<br>")}</div>` : ""}
    `;
    renderQueue();
    if (isUnsupported) toast(caps.summaryFa, true);
  } catch (error) {
    toast(`بررسی موتور ناموفق بود: ${String(error)}`, true);
  }
}

const syncThemeToggle = () => {
  const isLight = document.documentElement.dataset.theme === "light";
  const toggle = $("#theme-toggle");
  toggle.querySelector(".theme-toggle-icon")!.textContent = isLight ? "☾" : "☀";
  toggle.querySelector(".theme-toggle-label")!.textContent = isLight ? "حالت تیره" : "حالت روشن";
  toggle.setAttribute("aria-pressed", String(isLight));
};
syncThemeToggle();
$("#theme-toggle").addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem("subhardener-theme", next);
  } catch {
    // Theme still applies for this session if storage is unavailable.
  }
  syncThemeToggle();
});

$("#choose-video").addEventListener("click", () => void selectVideo());
$("#choose-subtitle").addEventListener("click", () => void selectExternalSubtitle());
$("#remove-video").addEventListener("click", () => {
  media = null;
  externalSubtitle = null;
  externalSubtitleInfo = null;
  selectedSubtitleIndex = null;
  selectedAudioIndices.clear();
  $("#external-label").textContent = "فایل SRT، ASS، SSA یا VTT را اضافه کن.";
  $("#subtitle-meta-card").classList.add("hidden");
  $("#subtitle-warning").classList.add("hidden");
  $("#clear-external").classList.add("hidden");
  refreshMediaCard();
  renderSubtitleOptions();
  renderAudioOptions();
  updateStyleModeHint();
  refreshReadyState();
  void refreshSizeEstimate();
});
$("#clear-external").addEventListener("click", () => {
  externalSubtitle = null;
  externalSubtitleInfo = null;
  $("#external-label").textContent = "فایل SRT، ASS، SSA یا VTT را اضافه کن.";
  $("#subtitle-meta-card").classList.add("hidden");
  $("#subtitle-warning").classList.add("hidden");
  $("#clear-external").classList.add("hidden");
  renderSubtitleOptions();
  updateStyleModeHint();
  refreshReadyState();
});

$("#preserve-ass-style").addEventListener("change", () => {
  updateStyleModeHint();
  renderExternalSubtitleMeta();
});

document.querySelectorAll<HTMLButtonElement>("[data-container]").forEach((btn) => {
  btn.addEventListener("click", () => {
    selectedContainer = btn.dataset.container as OutputContainer;
    document.querySelectorAll<HTMLButtonElement>("[data-container]").forEach((item) => {
      const isActive = item.dataset.container === selectedContainer;
      item.classList.toggle("selected", isActive);
      const check = item.querySelector(".profile-check")!;
      check.textContent = isActive ? "✓" : "○";
      check.classList.toggle("muted", !isActive);
      const badge = item.querySelector("b")!;
      badge.textContent = isActive ? "ACTIVE" : item.dataset.container!.toUpperCase();
    });
    void refreshSizeEstimate();
  });
});

$("#output-profile").addEventListener("change", () => {
  selectedProfile = ($("#output-profile") as HTMLSelectElement).value as OutputProfile;
  $("#profile-desc").textContent = PROFILE_DESCRIPTIONS[selectedProfile];
  $("#custom-output-grid").classList.toggle("hidden", selectedProfile !== "custom");
  void refreshSizeEstimate();
});

$("#crf-slider").addEventListener("input", () => {
  $("#crf-value").textContent = ($("#crf-slider") as HTMLInputElement).value;
  scheduleSizeEstimate();
});
["#preset-select", "#audio-mode", "#stereo-downmix"].forEach((sel) =>
  $(sel).addEventListener("change", () => void refreshSizeEstimate())
);

$("#convert-button").addEventListener("click", () => void beginConversion());
$("#cancel-button").addEventListener("click", async () => {
  try {
    await invoke("cancel_conversion");
    toast("درخواست لغو ارسال شد.");
  } catch (error) {
    toast(String(error), true);
  }
});
$("#recheck-tools").addEventListener("click", () => {
  void refreshTools();
  void refreshFonts();
});
["#font-size", "#outline", "#margin", "#font-name", "#text-color", "#bg-color", "#bg-enabled"].forEach((selector) =>
  $(selector).addEventListener("input", updatePreview)
);
$("#open-fullscreen-preview").addEventListener("click", openFullscreenPreview);
$("#close-fullscreen-preview").addEventListener("click", closeFullscreenPreview);

const fsVideo = $("#fs-video") as HTMLVideoElement;
fsVideo.addEventListener("error", () => {
  if (!media) return;
  fsVideo.classList.add("hidden");
  const placeholder = $("#fs-placeholder");
  placeholder.textContent =
    "فرمت یا کدک این ویدیو (مثل MKV/HEVC) در پیش‌نمایش WebView2 قابل پخش نیست؛ پیش‌نمایش تقریبی زیرنویس روی پس‌زمینه نمونه نمایش داده می‌شود و تبدیل نهایی توسط FFmpeg/libass انجام می‌گیرد.";
  placeholder.classList.remove("hidden");
  updatePreview();
});
fsVideo.addEventListener("loadedmetadata", updatePreview);
window.addEventListener("resize", () => {
  if (!$("#fs-preview").classList.contains("hidden")) {
    updatePreview();
  }
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeFullscreenPreview();
});
document.addEventListener("fullscreenchange", () => {
  if (!document.fullscreenElement && !$("#fs-preview").classList.contains("hidden")) {
    closeFullscreenPreview();
  }
  updatePreview();
});

const syncFromFs = (fsSel: string, mainSel: string) => {
  $(fsSel).addEventListener("input", () => {
    const from = $(fsSel) as HTMLInputElement;
    const to = $(mainSel) as HTMLInputElement;
    if (from.type === "checkbox") to.checked = from.checked;
    else to.value = from.value;
    updatePreview();
  });
};
syncFromFs("#fs-font-size", "#font-size");
syncFromFs("#fs-margin", "#margin");
syncFromFs("#fs-outline", "#outline");
syncFromFs("#fs-text-color", "#text-color");
syncFromFs("#fs-bg-color", "#bg-color");
syncFromFs("#fs-bg-enabled", "#bg-enabled");

$(".nav-list")
  .querySelectorAll<HTMLButtonElement>(".nav-item")
  .forEach((button) => {
    button.addEventListener("click", () => showView(button.dataset.view ?? "convert"));
  });

$("#add-current-to-queue").addEventListener("click", () => void addCurrentToQueue());
$("#queue-add-videos").addEventListener("click", async () => {
  const selected = await open({
    multiple: true,
    directory: false,
    title: "افزودن ویدئوها به صف پردازش",
    filters: [{ name: "Video", extensions: Array.from(VIDEO_EXTENSIONS) }]
  });
  const paths = Array.isArray(selected) ? selected : typeof selected === "string" ? [selected] : [];
  if (paths.length) await addVideosToQueue(paths);
});
$("#queue-start").addEventListener("click", () => void startQueue());
$("#queue-cancel-current").addEventListener("click", async () => {
  queueCancelCurrentRequested = true;
  try {
    await invoke("cancel_conversion");
    toast("کار جاری لغو می‌شود و صف با کار بعدی ادامه پیدا می‌کند.");
  } catch (error) {
    toast(String(error), true);
  }
});
$("#queue-stop").addEventListener("click", async () => {
  queueStopRequested = true;
  queueCancelCurrentRequested = true;
  try {
    await invoke("cancel_conversion");
    toast("صف متوقف می‌شود؛ کارهای باقی‌مانده در صف می‌مانند.");
  } catch (error) {
    toast(String(error), true);
  }
});
$("#queue-clear-finished").addEventListener("click", () => {
  queueJobs = queueJobs.filter((job) => job.status === "queued" || job.status === "running");
  renderQueue();
});

void getCurrentWebview()
  .onDragDropEvent((event) => {
    const dropzone = $("#video-dropzone");
    if (event.payload.type === "enter" || event.payload.type === "over") {
      dropzone.classList.add("drag-over");
    } else if (event.payload.type === "drop") {
      dropzone.classList.remove("drag-over");
      void handleDroppedPaths(event.payload.paths);
    } else {
      dropzone.classList.remove("drag-over");
    }
  })
  .catch(() => undefined);

void listen<Progress>("conversion-progress", (event) => {
  const progress = event.payload;
  const bar = $("#progress-bar");
  if (progress.indeterminate) {
    bar.classList.add("indeterminate");
    bar.style.width = "35%";
    $("#progress-percent").textContent = prettyDuration(progress.outTimeSeconds, true);
    $("#progress-state").textContent = "در حال تبدیل (مدت نامشخص)…";
  } else {
    bar.classList.remove("indeterminate");
    $("#progress-percent").textContent = `${Math.round(progress.percent)}%`;
    bar.style.width = `${progress.percent}%`;
    $("#progress-state").textContent =
      progress.state === "finishing"
        ? "در حال نهایی‌سازی فایل…"
        : progress.state === "completed"
          ? "تبدیل کامل شد"
          : "در حال تبدیل ویدئو…";
  }
  const eta = renderProgressDetails(progress);
  if (runningQueueJob) {
    runningQueueJob.progress = progress.percent;
    runningQueueJob.indeterminate = progress.indeterminate;
    const row = document.querySelector(`[data-job-id="${runningQueueJob.id}"]`);
    const barEl = row?.querySelector<HTMLElement>(".queue-progress-bar");
    if (barEl) {
      barEl.classList.toggle("indeterminate", progress.indeterminate);
      barEl.style.width = progress.indeterminate ? "35%" : `${progress.percent}%`;
    }
    const statusEl = row?.querySelector(".queue-status");
    if (statusEl) {
      // Same LTR isolation as the main progress line: speed/engine stay in
      // their own left-to-right unit inside the Persian status text.
      const speed = progress.speed && progress.speed !== "—" ? progress.speed : "—";
      const details = [`<bdi class="ltr-value" dir="ltr">${escapeHtml(speed)}</bdi>`];
      if (progress.encoder) {
        details.push(`<bdi class="ltr-value" dir="ltr">${escapeHtml(progress.encoder)}</bdi>`);
      }
      if (eta !== null) details.push(formatEtaFa(eta));
      statusEl.innerHTML = progress.indeterminate
        ? `${QUEUE_STATUS_LABELS.running} · ${details.join(" · ")}`
        : `${QUEUE_STATUS_LABELS.running} · ${Math.round(progress.percent)}% · ${details.join(" · ")}`;
    }
  }
});

void listen<{ state: string; outputPath: string }>("conversion-finished", (event) => {
  const bar = $("#progress-bar");
  bar.classList.remove("indeterminate");
  if (event.payload.state === "completed") {
    $("#progress-state").textContent = "تبدیل کامل شد";
    $("#progress-percent").textContent = "100%";
    bar.style.width = "100%";
  } else if (event.payload.state === "failed") {
    $("#progress-state").textContent = "تبدیل با خطا متوقف شد";
  } else {
    $("#progress-state").textContent = "تبدیل لغو شد";
  }
  if (event.payload.state !== "completed") {
    $("#progress-speed").innerHTML =
      'سرعت پردازش: <bdi class="ltr-value" dir="ltr">—</bdi>';
  }
});

renderQueue();
void refreshFonts();
void refreshTools();
updateStyleModeHint();
refreshReadyState();
