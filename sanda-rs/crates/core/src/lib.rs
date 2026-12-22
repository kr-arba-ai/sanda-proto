//! 산다 엔진. 화면(UI)에 의존하지 않으며, 편집기·발표 화면·내보내기가 모두 같은 코드를 쓴다.
//!
//! `script`(글) → [`Document`] → [`Scene`](좌표) → [`Plan`](시간) → `svg`(그림)

pub mod examples;
pub mod layout;
pub mod merge;
pub mod model;
pub mod page;
pub mod plan;
pub mod scene;
pub mod script;
pub mod svg;
pub mod sync;

pub use model::*;
pub use plan::{Frame, Key, Plan, Prim, Scope};
pub use scene::{Route, Scene};
