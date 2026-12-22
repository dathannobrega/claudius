#include "sim.h"

#include "building/monument.h"
#include "building/properties.h"
#include "core/config.h"
#include "core/encoding.h"
#include "core/image.h"
#include "core/random.h"
#include "game/campaign.h"
#include "game/resource.h"
#include "game/settings.h"
#include "game/state.h"
#include "online/headless_platform.h"
#include "platform/file_manager.h"
#include "platform/prefs.h"
#include "scenario/scenario.h"
#include "translation/translation.h"

int sim_init_headless(const char *work_dir)
{
    if (!platform_file_manager_set_base_path(work_dir)) {
        return 0;
    }
    pref_save_user_dir(work_dir);
    headless_set_renderer();
    headless_show_window();
    settings_load();
    config_load();
    scenario_settings_init();
    game_campaign_clear();
    game_state_unpause();
    encoding_determine(LANGUAGE_ENGLISH);
    translation_load(LANGUAGE_ENGLISH);
    image_load_climate(CLIMATE_CENTRAL, 0, 1, 0);
    random_init();
    model_reset();
    building_monument_reset_stages();
    building_properties_init();
    game_state_init();
    resource_init();
    sim_set_online(1);
    return 1;
}
