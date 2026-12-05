#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shobjidl.h>
#include <shlwapi.h>
#include <combaseapi.h>
#include <atomic>
#include <string>
#include <vector>
#include <cwctype>
#include <new>

#pragma comment(lib, "shlwapi.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "user32.lib")

namespace {
const CLSID kCommandId = {0x5d5832a7, 0x5e6e, 0x4c4b, {0x9e, 0x6e, 0x9e, 0x50, 0x7c, 0xc7, 0xa8, 0x12}};
std::atomic<long> g_objects{0};
std::atomic<long> g_locks{0};
HMODULE g_module = nullptr;

bool supported(const wchar_t* path) {
    const wchar_t* dot = wcsrchr(path, L'.');
    if (!dot) return false;
    std::wstring ext(dot);
    for (auto& ch : ext) ch = static_cast<wchar_t>(towlower(ch));
    static const wchar_t* allowed[] = {
        L".pdf", L".png", L".jpg", L".jpeg", L".jfif", L".gif", L".tif", L".tiff",
        L".bmp", L".webp", L".doc", L".docx", L".xls", L".xlsx",
        L".ppt", L".pptx"
    };
    for (const auto* value : allowed) if (ext == value) return true;
    return false;
}

std::string utf8(const wchar_t* value) {
    const int length = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value, -1, nullptr, 0, nullptr, nullptr);
    if (length < 1) return {};
    std::string result(static_cast<size_t>(length), '\0');
    if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value, -1, result.data(), length, nullptr, nullptr)) return {};
    result.pop_back();
    return result;
}

void append_json_string(std::string& out, const std::string& value) {
    out.push_back('"');
    const char hex[] = "0123456789abcdef";
    for (unsigned char ch : value) {
        if (ch == '"' || ch == '\\') { out.push_back('\\'); out.push_back(static_cast<char>(ch)); }
        else if (ch < 0x20) { out += "\\u00"; out.push_back(hex[ch >> 4]); out.push_back(hex[ch & 15]); }
        else out.push_back(static_cast<char>(ch));
    }
    out.push_back('"');
}

HRESULT launch_app(const std::vector<std::wstring>& paths) {
    wchar_t registered[32768] = {};
    DWORD registered_size = sizeof(registered);
    std::wstring executable;
    if (RegGetValueW(HKEY_CURRENT_USER, L"Software\\Xiaomishu\\BatchPrint", L"Executable",
                     RRF_RT_REG_SZ, nullptr, registered, &registered_size) == ERROR_SUCCESS &&
        GetFileAttributesW(registered) != INVALID_FILE_ATTRIBUTES) {
        executable = registered;
    }
    wchar_t module_path[32768] = {};
    if (executable.empty()) {
        const DWORD length = GetModuleFileNameW(g_module, module_path, 32768);
        if (length == 0 || length >= 32768) return HRESULT_FROM_WIN32(GetLastError());
        std::wstring directory(module_path);
        for (int i = 0; i < 2; ++i) {
            const auto separator = directory.find_last_of(L"\\/");
            if (separator == std::wstring::npos) return HRESULT_FROM_WIN32(ERROR_PATH_NOT_FOUND);
            directory.resize(separator);
        }
        executable = directory + L"\\finance-assistant.exe";
    }
    if (GetFileAttributesW(executable.c_str()) == INVALID_FILE_ATTRIBUTES) return HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND);

    wchar_t temp[MAX_PATH] = {};
    if (!GetTempPathW(MAX_PATH, temp)) return HRESULT_FROM_WIN32(GetLastError());
    GUID id;
    if (FAILED(CoCreateGuid(&id))) return E_FAIL;
    wchar_t guid[40] = {};
    StringFromGUID2(id, guid, 40);
    const std::wstring manifest = std::wstring(temp) + L"xiaomishu-batch-" + guid + L".json";

    std::string content = "[";
    for (const auto& path : paths) {
        if (content.size() > 900000) return HRESULT_FROM_WIN32(ERROR_BUFFER_OVERFLOW);
        if (content.size() > 1) content.push_back(',');
        append_json_string(content, utf8(path.c_str()));
    }
    content.push_back(']');

    HANDLE file = CreateFileW(manifest.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return HRESULT_FROM_WIN32(GetLastError());
    DWORD written = 0;
    const BOOL saved = WriteFile(file, content.data(), static_cast<DWORD>(content.size()), &written, nullptr);
    CloseHandle(file);
    if (!saved || written != content.size()) { DeleteFileW(manifest.c_str()); return E_FAIL; }

    std::wstring command = L"\"" + executable + L"\" --batch-print-manifest \"" + manifest + L"\"";
    STARTUPINFOW startup = { sizeof(startup) };
    PROCESS_INFORMATION process = {};
    const BOOL started = CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, FALSE, CREATE_SUSPENDED, nullptr, nullptr, &startup, &process);
    if (!started) { const DWORD error = GetLastError(); DeleteFileW(manifest.c_str()); return HRESULT_FROM_WIN32(error); }
    // The launcher can forward the selection and exit immediately. Give it
    // Explorer's foreground permission before it can contact the tray instance.
    AllowSetForegroundWindow(process.dwProcessId);
    HRESULT result = S_OK;
    if (ResumeThread(process.hThread) == static_cast<DWORD>(-1)) {
        result = HRESULT_FROM_WIN32(GetLastError());
        TerminateProcess(process.hProcess, 1);
        DeleteFileW(manifest.c_str());
    }
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    return result;
}

class BatchPrintCommand final : public IExplorerCommand {
    std::atomic<ULONG> refs_{1};
public:
    BatchPrintCommand() { ++g_objects; }
    ~BatchPrintCommand() { --g_objects; }

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id == IID_IUnknown || id == IID_IExplorerCommand) { *result = static_cast<IExplorerCommand*>(this); AddRef(); return S_OK; }
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs_; }
    ULONG STDMETHODCALLTYPE Release() override { const ULONG count = --refs_; if (!count) delete this; return count; }
    HRESULT STDMETHODCALLTYPE GetTitle(IShellItemArray*, LPWSTR* title) override { return SHStrDupW(L"使用财务小秘书批量打印", title); }
    HRESULT STDMETHODCALLTYPE GetIcon(IShellItemArray*, LPWSTR* icon) override { if (icon) *icon = nullptr; return E_NOTIMPL; }
    HRESULT STDMETHODCALLTYPE GetToolTip(IShellItemArray*, LPWSTR* tip) override { return SHStrDupW(L"先核对文件和打印设置，再开始打印", tip); }
    HRESULT STDMETHODCALLTYPE GetCanonicalName(GUID* id) override { if (!id) return E_POINTER; *id = kCommandId; return S_OK; }
    HRESULT STDMETHODCALLTYPE GetState(IShellItemArray* items, BOOL, EXPCMDSTATE* state) override {
        if (!state) return E_POINTER;
        *state = ECS_ENABLED;
        // Explorer can probe the command before supplying the selection.
        // Keep it discoverable for that probe; filter actual items below.
        if (!items) return S_OK;
        DWORD count = 0;
        if (FAILED(items->GetCount(&count))) return S_OK;
        if (count == 0) return S_OK;
        *state = ECS_DISABLED;
        for (DWORD i = 0; i < count; ++i) {
            IShellItem* item = nullptr;
            if (FAILED(items->GetItemAt(i, &item))) continue;
            LPWSTR path = nullptr;
            if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &path)) && path) {
                if (supported(path)) *state = ECS_ENABLED;
                CoTaskMemFree(path);
            }
            item->Release();
            if (*state == ECS_ENABLED) break;
        }
        return S_OK;
    }
    HRESULT STDMETHODCALLTYPE Invoke(IShellItemArray* items, IBindCtx*) override {
        if (!items) return E_INVALIDARG;
        DWORD count = 0;
        if (FAILED(items->GetCount(&count))) return E_FAIL;
        std::vector<std::wstring> paths;
        for (DWORD i = 0; i < count; ++i) {
            IShellItem* item = nullptr;
            if (FAILED(items->GetItemAt(i, &item))) continue;
            LPWSTR path = nullptr;
            if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &path)) && path) {
                if (supported(path)) paths.emplace_back(path);
                CoTaskMemFree(path);
            }
            item->Release();
        }
        return paths.empty() ? E_INVALIDARG : launch_app(paths);
    }
    HRESULT STDMETHODCALLTYPE GetFlags(EXPCMDFLAGS* flags) override { if (!flags) return E_POINTER; *flags = ECF_DEFAULT; return S_OK; }
    HRESULT STDMETHODCALLTYPE EnumSubCommands(IEnumExplorerCommand** commands) override { if (commands) *commands = nullptr; return E_NOTIMPL; }
};

class CommandFactory final : public IClassFactory {
    std::atomic<ULONG> refs_{1};
public:
    CommandFactory() { ++g_objects; }
    ~CommandFactory() { --g_objects; }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id == IID_IUnknown || id == IID_IClassFactory) { *result = static_cast<IClassFactory*>(this); AddRef(); return S_OK; }
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs_; }
    ULONG STDMETHODCALLTYPE Release() override { const ULONG count = --refs_; if (!count) delete this; return count; }
    HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown* outer, REFIID id, void** result) override {
        if (outer) return CLASS_E_NOAGGREGATION;
        auto* command = new (std::nothrow) BatchPrintCommand();
        if (!command) return E_OUTOFMEMORY;
        const HRESULT status = command->QueryInterface(id, result);
        command->Release();
        return status;
    }
    HRESULT STDMETHODCALLTYPE LockServer(BOOL lock) override { if (lock) ++g_locks; else --g_locks; return S_OK; }
};
}

extern "C" BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) g_module = module;
    return TRUE;
}

extern "C" HRESULT __stdcall DllGetClassObject(REFCLSID clsid, REFIID id, void** result) {
    if (clsid != kCommandId) return CLASS_E_CLASSNOTAVAILABLE;
    auto* factory = new (std::nothrow) CommandFactory();
    if (!factory) return E_OUTOFMEMORY;
    const HRESULT status = factory->QueryInterface(id, result);
    factory->Release();
    return status;
}

extern "C" HRESULT __stdcall DllCanUnloadNow() { return g_objects.load() == 0 && g_locks.load() == 0 ? S_OK : S_FALSE; }
