// C++ bridge: install the bundled nx-hbloader forwarder NSP and relaunch.
// Called from the C applet guide.
#include <switch.h>
#include <cstring>
#include <memory>
#include <new>
#include "nspmini.hpp"

namespace {
constexpr u64 kTitleId = 0x0100f52556454000ULL;

bool has_current_version(NsApplicationControlSource source, NsApplicationControlData &control) {
    u64 size = 0;
    const Result result = nsGetApplicationControlData(source, kTitleId, &control,
                                                       sizeof(control), &size);
    return R_SUCCEEDED(result) && size >= sizeof(control.nacp) &&
           std::strncmp(control.nacp.display_version, VERA_CLIENT_VERSION,
                        sizeof(control.nacp.display_version)) == 0;
}

int refresh_forwarder_version() {
    const std::unique_ptr<NsApplicationControlData> control(new (std::nothrow) NsApplicationControlData);
    if (!control || R_FAILED(nsInitialize())) return -2;
    if (!has_current_version(NsApplicationControlSource_StorageOnly, *control)) {
        nsExit();
        return -2;
    }

    // The HOME menu can retain the control data for this same title ID.
    Service manager{};
    if (R_SUCCEEDED(nsGetApplicationManagerInterface(&manager))) {
        constexpr u32 invalidate_control_cache = 404;
        serviceDispatchIn(&manager, invalidate_control_cache, kTitleId);
        serviceClose(&manager);
    }
    const bool current = has_current_version(NsApplicationControlSource_Storage, *control);
    nsExit();
    return current ? 0 : -3;
}
}

extern "C" int ver20k_install_forwarder(void) {
    if (!mini::InstallSD("romfs:/nsp_forwarder.nsp")) {
        return -1;
    }
    // The forwarder NSP uses the SAME title id as this app (0100f52556454000),
    // so relaunching it keeps program id / save data identical. The forwarder
    // (nx-hbloader) then loads sdmc:/switch/vera20k/vera20k-client.nro as an
    // Application.
    const int version_result = refresh_forwarder_version();
    if (version_result != 0) return version_result;
    appletRequestLaunchApplication(kTitleId, nullptr);
    return 0;
}
