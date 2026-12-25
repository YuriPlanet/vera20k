//! Simulation tests that drive whole retail scenarios through `headless_scenario`,
//! loaded without the modules and drivers of the crates above (`driverless`). A
//! computer house that plays VERA AI's commander stays idle here; the tests that
//! need its think, or a module, run in `vera20k-headless`.

#[cfg(all(test, tests_sim_headless_retail))]
mod ai_build_need_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod aircraft;
#[cfg(all(test, tests_sim_headless_retail))]
mod building_ai_sale_tag_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod boarding_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod combat;
#[cfg(all(test, tests_sim_headless_retail))]
mod locomotor_lift_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod mcv_deploy_retask_retail_tests;
#[cfg(all(test, tests_sim_headless_movement))]
mod movement;
#[cfg(all(test, any(tests_sim_headless_retail, tests_sim_headless_world)))]
pub(crate) mod ore_growth;
#[cfg(all(test, tests_sim_headless_retail))]
mod pathfinding;
#[cfg(all(test, tests_sim_headless_retail))]
mod production;
#[cfg(all(test, tests_sim_headless_retail))]
mod radiation_native_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod replay_authored_lockstep_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod replay_headless_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod scenario_fillsilos_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod scenario_launch_identity_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod scenario_special_money_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod seat_credits_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod skirmish_cheats_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod spy_infiltration_retail_tests;
#[cfg(all(test, tests_sim_headless_retail))]
mod superweapon;
#[cfg(all(test, tests_sim_headless_retail))]
mod trigger_runtime_skirmish_map_tests;
#[cfg(all(test, tests_sim_headless_world))]
mod world;
