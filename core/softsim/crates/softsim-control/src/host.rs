use crate::error::{ControlError, Result};
use crate::types::DataPolicy;

/// L4 host contract. Mirrors `interfaces/host_api.h`; the only place allowed to
/// run root commands (resetprop / settings / process launch).
pub trait HostApi: Send + Sync {
    fn set_property(&self, key: &str, value: &str) -> Result<()>;
    fn get_property(&self, key: &str) -> Result<String>;
    fn start_process(&self, command: &str) -> Result<()>;
}

/// Host implementation for tests: records every privileged call.
#[derive(Default)]
pub struct RecordingHost {
    pub properties: std::sync::Mutex<Vec<(String, String)>>,
    pub processes: std::sync::Mutex<Vec<String>>,
}

impl HostApi for RecordingHost {
    fn set_property(&self, key: &str, value: &str) -> Result<()> {
        self.properties
            .lock()
            .map_err(|_| ControlError::Internal("host property lock poisoned"))?
            .push((key.to_string(), value.to_string()));
        Ok(())
    }

    fn get_property(&self, key: &str) -> Result<String> {
        self.properties
            .lock()
            .map_err(|_| ControlError::Internal("host property lock poisoned"))?
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .ok_or(ControlError::Internal("property not set"))
    }

    fn start_process(&self, command: &str) -> Result<()> {
        self.processes
            .lock()
            .map_err(|_| ControlError::Internal("host process lock poisoned"))?
            .push(command.to_string());
        Ok(())
    }
}

/// Apply the data policy entirely through the host API.
pub fn apply_policy(host: &dyn HostApi, policy: &DataPolicy) -> Result<()> {
    host.set_property("gsm.vsim.status", &policy.vsim_status)?;
    host.start_process(&format!(
        "settings put global softsim_state {}",
        policy.softsim_state
    ))?;
    host.start_process(&format!(
        "settings put global oplus_customize_multi_sim_network_primary_slot {}",
        policy.primary_slot
    ))?;
    host.start_process(&format!(
        "settings put global mobile_data {}",
        i32::from(policy.mobile_data)
    ))?;
    Ok(())
}

/// Read back the policy-relevant properties for WebUI status.
pub fn policy_status(host: &dyn HostApi) -> Result<PolicyStatus> {
    Ok(PolicyStatus {
        vsim_status: host.get_property("gsm.vsim.status").unwrap_or_default(),
        softsim_state: host
            .get_property("softsim_state")
            .unwrap_or_else(|_| host.get_property("gsm.sim.state").unwrap_or_default()),
        mobile_data: host.get_property("mobile_data").unwrap_or_default(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolicyStatus {
    pub vsim_status: String,
    pub softsim_state: String,
    pub mobile_data: String,
}
