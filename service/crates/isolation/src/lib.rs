//! Runs each job in a process of its own.
//!
//! A process handles one job and ends. So a document that crashes it, fills its memory or never
//! ends takes nothing else along, and nothing of it is left when the next one comes. The process
//! gives up files, the network and other programs before it sees a document ([`sandbox`]).
//!
//! - [`worker::serve`] is the life of such a process.
//! - `pool` starts them, with limits on time, memory, output and number.
//! - `data` is what the two exchange: bytes in memory while they are few, else a file without a
//!   name, so that the process that listens stays small whatever it passes on.

#[cfg(feature = "pool")]
pub mod data;
#[cfg(feature = "pool")]
pub mod pool;
pub mod sandbox;
pub mod worker;
