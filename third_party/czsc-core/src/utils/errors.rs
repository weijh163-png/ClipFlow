use crate::error_chain::expand_error_chain;
use czsc_derive::CZSCErrorDerive;
use thiserror::Error;

#[derive(Debug, Error, CZSCErrorDerive)]
pub enum CoreUtilsErorr {
    #[error("{}", expand_error_chain(.0))]
    Unexpected(anyhow::Error),
}
