/* Ajan icin whisper.cpp CUDA/CPU kabugu: ayni klasordeki whisper.dll + ggml-cuda.dll'i dinamik yukler. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <string.h>
#include "whisper.h"

#define API __declspec(dllexport)

typedef void (*fn_log_set)(ggml_log_callback, void *);
typedef struct whisper_context_params *(*fn_ctx_params)(void);
typedef void (*fn_free_ctx_params)(struct whisper_context_params *);
typedef struct whisper_context *(*fn_init)(const char *, struct whisper_context_params);
typedef struct whisper_full_params *(*fn_full_params)(enum whisper_sampling_strategy);
typedef void (*fn_free_params)(struct whisper_full_params *);
typedef int (*fn_full)(struct whisper_context *, struct whisper_full_params, const float *, int);
typedef int (*fn_n_seg)(struct whisper_context *);
typedef const char *(*fn_seg_text)(struct whisper_context *, int);
typedef void (*fn_free)(struct whisper_context *);
typedef void (*fn_load_all_from)(const char *);

static HMODULE g_whisper = NULL;
static HMODULE g_ggml = NULL;
static fn_log_set p_log_set = NULL;
static fn_ctx_params p_ctx_params = NULL;
static fn_free_ctx_params p_free_ctx_params = NULL;
static fn_init p_init = NULL;
static fn_full_params p_full_params = NULL;
static fn_free_params p_free_params = NULL;
static fn_full p_full = NULL;
static fn_n_seg p_n_seg = NULL;
static fn_seg_text p_seg_text = NULL;
static fn_free p_free = NULL;
/* Butun islevler bulundu mu; eksikse NULL cagrilmaz. */
static int g_hazir = 0;

static void sessiz(enum ggml_log_level l, const char *t, void *u) { (void)l; (void)t; (void)u; }

static int yukle_dll(void) {
    if (g_whisper) return g_hazir;
    HMODULE self = NULL;
    if (!GetModuleHandleExA(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            (LPCSTR)&yukle_dll, &self)) {
        return 0;
    }
    char dir[MAX_PATH];
    DWORD len = GetModuleFileNameA(self, dir, MAX_PATH);
    if (len == 0 || len >= MAX_PATH) return 0;
    char *slash = strrchr(dir, '\\');
    if (!slash) return 0;
    *slash = '\0';

    char path[MAX_PATH];
    DWORD flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
    SetDllDirectoryA(dir);

    /* Once ggml.dll uzerinden bu klasordeki ggml-cuda.dll / ggml-cpu-x64.dll arka uclarini yukle. */
    lstrcpynA(path, dir, MAX_PATH);
    lstrcatA(path, "\\ggml.dll");
    g_ggml = LoadLibraryExA(path, NULL, flags);
    if (g_ggml) {
        fn_load_all_from load_all = (fn_load_all_from)GetProcAddress(g_ggml, "ggml_backend_load_all_from_path");
        if (load_all) load_all(dir);
    }

    lstrcpynA(path, dir, MAX_PATH);
    lstrcatA(path, "\\whisper.dll");
    g_whisper = LoadLibraryExA(path, NULL, flags);
    if (!g_whisper) return 0;

    p_log_set = (fn_log_set)GetProcAddress(g_whisper, "whisper_log_set");
    p_ctx_params = (fn_ctx_params)GetProcAddress(g_whisper, "whisper_context_default_params_by_ref");
    p_free_ctx_params = (fn_free_ctx_params)GetProcAddress(g_whisper, "whisper_free_context_params");
    p_init = (fn_init)GetProcAddress(g_whisper, "whisper_init_from_file_with_params");
    p_full_params = (fn_full_params)GetProcAddress(g_whisper, "whisper_full_default_params_by_ref");
    p_free_params = (fn_free_params)GetProcAddress(g_whisper, "whisper_free_params");
    p_full = (fn_full)GetProcAddress(g_whisper, "whisper_full");
    p_n_seg = (fn_n_seg)GetProcAddress(g_whisper, "whisper_full_n_segments");
    p_seg_text = (fn_seg_text)GetProcAddress(g_whisper, "whisper_full_get_segment_text");
    p_free = (fn_free)GetProcAddress(g_whisper, "whisper_free");

    g_hazir = p_ctx_params && p_free_ctx_params && p_init && p_full_params && p_free_params &&
           p_full && p_n_seg && p_seg_text && p_free;
    return g_hazir;
}

API struct whisper_context *ajan_yukle(const char *yol, int gpu) {
    if (!yukle_dll()) return NULL;
    if (p_log_set) p_log_set(sessiz, NULL);
    struct whisper_context_params *cp = p_ctx_params();
    cp->use_gpu = gpu != 0;
    cp->flash_attn = true;
    struct whisper_context *c = p_init(yol, *cp);
    p_free_ctx_params(cp);
    return c;
}

static bool kesilsin_mi(void *u) { return u && *(const volatile unsigned char *)u != 0; }

/* sigar'i asan metin UTF-8 karakter ortasindan kesilmez. */
static int utf8_sinir(const char *t, int k) {
    while (k > 0 && ((unsigned char)t[k] & 0xC0) == 0x80) k--;
    return k;
}

/* istem ve iptal NULL olabilir. dil: "tr" ya da "auto". *iptal sifirdan farkli olunca ceviri birakilir (-1). */
static int yaz(struct whisper_context *c, const float *ses, int n, int is, char *cikti, int sigar,
               const char *dil, const char *istem, const unsigned char *iptal) {
    if (!c || !ses || n <= 0 || !cikti || sigar <= 0 || !g_hazir) return -1;
    /* GPU (CUDA/Metal) uzerinde Beam Search (3) dusuk gecikmeyle calisir ve Turkce+Ingilizce dogrulugu korur. */
    struct whisper_full_params *p = p_full_params(WHISPER_SAMPLING_BEAM_SEARCH);
    p->beam_search.beam_size = 3;
    p->language = dil;
    p->initial_prompt = istem;
    p->n_threads = is > 0 ? is : 6;
    p->no_context = true;
    p->no_timestamps = true;
    p->single_segment = (n <= 16000 * 15);
    p->print_progress = false;
    p->print_realtime = false;
    p->print_timestamps = false;
    p->print_special = false;
    p->suppress_blank = true;
    p->suppress_nst = true;
    p->temperature = 0.0f;
    p->temperature_inc = 0.2f;
    p->no_speech_thold = 0.65f;
    p->entropy_thold = 2.4f;
    p->logprob_thold = -1.0f;
    p->audio_ctx = 0;
    p->max_tokens = n / 16000 * 16 + 48;
    if (iptal) {
        p->abort_callback = kesilsin_mi;
        p->abort_callback_user_data = (void *)iptal;
    }
    int r = p_full(c, *p, ses, n);
    p_free_params(p);
    if (r != 0) return -1;
    int yazilan = 0;
    cikti[0] = 0;
    for (int i = 0; i < p_n_seg(c); i++) {
        const char *t = p_seg_text(c, i);
        int k = (int)strlen(t);
        if (yazilan + k >= sigar) k = utf8_sinir(t, sigar - 1 - yazilan);
        if (k <= 0) break;
        memcpy(cikti + yazilan, t, k);
        yazilan += k;
    }
    cikti[yazilan] = 0;
    return yazilan;
}

static const char *VARSAYILAN_ISTEM =
    "Türkçe ve İngilizce karışık bilgisayar komutları: Ajan, Riot Games, Riot Client, League of Legends, "
    "LoL, Valorant, Steam, Discord, WhatsApp, Chrome, Opera, Edge, YouTube, Spotify, Instagram, Gmail, "
    "GitHub, Visual Studio Code, VS Code, CodeBlocks, Antigravity, SolidWorks, Obsidian, PowerPoint, "
    "Word, Excel, PDF, Claude, Gemini, Ollama, Not Defteri, klasör, pencere, tıkla, yaz, aç, kapat, "
    "gönder, mesaj, sohbet, ara, bul, giriş yap, kullanıcı adı, şifre, yeni bölüm, özetle, çevir, kopyala, "
    "yapıştır, durdur.";

/* 16 kHz tek kanal float ses; istem NULL/bos ise varsayilan komut sozlugu kullanilir. */
API int ajan_yaziya_ipucu(struct whisper_context *c, const float *ses, int n, int is, const char *istem, char *cikti, int sigar) {
    return yaz(c, ses, n, is, cikti, sigar, "tr", (istem && istem[0]) ? istem : VARSAYILAN_ISTEM, NULL);
}

/* ajan_yaziya_ipucu; *iptal sifirdan farkli olunca ceviri yarida birakilir ve -1 doner. */
API int ajan_yaziya_iptalli(struct whisper_context *c, const float *ses, int n, int is, const char *istem,
                            const unsigned char *iptal, char *cikti, int sigar) {
    return yaz(c, ses, n, is, cikti, sigar, "tr", (istem && istem[0]) ? istem : VARSAYILAN_ISTEM, iptal);
}

/* 16 kHz tek kanal float ses. Donus: yazilan bayt (UTF-8, NUL dahil degil), hata: -1. */
API int ajan_yaziya(struct whisper_context *c, const float *ses, int n, int is, char *cikti, int sigar) {
    return ajan_yaziya_ipucu(c, ses, n, is, NULL, cikti, sigar);
}

/* Ders/video sesi: dil sesten bulunur, komut sozlugu verilmez (dokume sizar). */
API int ajan_yaziya_ders(struct whisper_context *c, const float *ses, int n, int is, char *cikti, int sigar) {
    return yaz(c, ses, n, is, cikti, sigar, "auto", NULL, NULL);
}

API void ajan_birak(struct whisper_context *c) {
    if (c && p_free) p_free(c);
}
