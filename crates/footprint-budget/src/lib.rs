//! Phase 5.2 application memory budgets: models, grouping, evaluation state
//! machine and advisory recommendations.
//!
//! Budgets are advisory soft limits only. This crate never enforces memory
//! limits and never executes optimization actions.

pub mod engine;
pub mod grouping;
pub mod model;
pub mod recommend;

pub use engine::{
    recommendation_action, recommendations_with_context, BudgetEngine, BudgetEvalInput,
    BudgetEvalOutput,
};
pub use grouping::{
    group_prepared, group_processes, group_usage, is_excluded, primary_instance_key, GroupWorld,
};
pub use model::*;
pub use recommend::{recommend, RecommendationContext};
