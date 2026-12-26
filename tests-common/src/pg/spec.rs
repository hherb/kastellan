//! The supervisor unit of a per-test Postgres cluster.

use std::path::Path;

use kastellan_supervisor::specs::postgres_service_spec;
use kastellan_supervisor::ServiceSpec;

use crate::test_unit::detached;

/// The unit [`PgInit::start`](super::PgInit::start) installs: the
/// production Postgres spec, [`detached`] from the production target
/// (issue 548), under the test's own `service_name` and with its two logs
/// named after it.
///
/// Pure: nothing is written and no supervisor is asked, so what a test
/// installs can be asserted without one (`crate::test_unit`'s tests do).
pub(crate) fn service_spec(
    postgres: &Path,
    data_dir: &Path,
    log_dir: &Path,
    service_name: &str,
) -> ServiceSpec {
    let mut spec = detached(postgres_service_spec(postgres, data_dir, log_dir));
    spec.name = service_name.to_string();
    spec.stdout_log = Some(log_dir.join(format!("{}.out", spec.name)));
    spec.stderr_log = Some(log_dir.join(format!("{}.err", spec.name)));
    spec
}
