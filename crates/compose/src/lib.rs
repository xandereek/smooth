//! The drawing side of the shell. Containers live in the system compositor, which animates
//! them on its own; what is inside them is painted with Direct2D only when it changes.
mod behind;
pub mod effect;
pub mod frames;
pub mod gfx;
pub mod glass;
pub mod lasso;
pub mod liquid;
pub mod loupe;
mod neck;
pub mod painter;
pub mod parts;
pub mod play;
pub mod reading;
pub mod shuffle;
pub mod stage;
pub mod thumbs;

pub use gfx::{Gfx, Layer};
pub use glass::{Backdrop, Glass, GlassStyle, Shape};
pub use liquid::{LiquidEngine, LiquidParams, LiquidShape, LiquidTarget};
pub use neck::Mouth;
pub use painter::{Align, Bitmap, Painter, TextStyle};
pub use stage::Stage;
pub use thumbs::{Thumbs, Trip};
