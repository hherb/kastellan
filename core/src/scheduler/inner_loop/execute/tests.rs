use super::*;

#[test]
fn a_plan_is_capped_by_the_per_plan_cap_and_stops_at_a_failure() {
    assert_eq!(StepPolicy::Plan.cap(), MAX_STEPS_PER_PLAN);
    assert!(StepPolicy::Plan.stops_on_error());
}

#[test]
fn a_sifts_reads_take_their_own_cap_and_run_past_a_failure() {
    assert_eq!(StepPolicy::SiftReads { cap: 200 }.cap(), 200);
    assert!(!StepPolicy::SiftReads { cap: 200 }.stops_on_error());
}
