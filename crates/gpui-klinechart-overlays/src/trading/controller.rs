//! Reusable order-drag and action-dispatch controller for [`TradingPrimitive`].

use std::fmt;
use std::sync::Arc;

use gpui_kit::{KeyDownEvent, MouseButton};
use gpui_klinechart::{ChartPointerEvent, PaneId, PointerAction, PointerEventKind};

use super::{TradingHit, TradingPrimitive};

type PriceSnapFn = Arc<dyn Fn(f64) -> f64 + Send + Sync>;

/// Domain-level action emitted by [`TradingInteractionHelper`] for host
/// order/position execution and persistence.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TradingAction {
    /// A draggable order line was dropped at a new price.
    OrderMoved {
        /// Identifier of the moved order.
        order_id: String,
        /// Order price when the drag started.
        original_price: f64,
        /// Committed price after drop.
        new_price: f64,
    },
    /// An active order drag was cancelled (via `Escape`, right-click, or
    /// [`TradingInteractionHelper::cancel_drag`]) and restored if still present.
    OrderMoveCancelled {
        /// Identifier of the cancelled order drag.
        order_id: String,
        /// Original order price restored on cancellation.
        original_price: f64,
    },
    /// The inline cancel button on a cancellable order was clicked.
    ///
    /// The order is not removed automatically; the host owns broker RPC and
    /// removal.
    OrderCancelClicked {
        /// Identifier of the clicked order.
        order_id: String,
    },
    /// The inline close button on a closable position was clicked.
    PositionCloseClicked {
        /// Identifier of the clicked position.
        position_id: String,
    },
    /// The inline reverse button on a reversible position was clicked.
    PositionReverseClicked {
        /// Identifier of the clicked position.
        position_id: String,
    },
}

#[derive(Debug, Clone)]
struct OrderDrag {
    order_id: String,
    original_price: f64,
}

fn same_price(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12
}

fn restore_order_price(trading: &mut TradingPrimitive, order_id: &str, price: f64) -> bool {
    let Some(mut order) = trading.orders().iter().find(|o| o.id == order_id).cloned() else {
        return false;
    };
    order.price = price;
    trading.try_upsert_order(order).is_ok()
}

/// Optional reusable interaction controller for [`TradingPrimitive`].
///
/// Manages vertical dragging of draggable working orders (with optional
/// host-provided tick/price snapping), `Escape`/right-click rollback, and
/// non-destructive emission of [`TradingAction`] events for cancel, close, and
/// reverse button clicks so hosts retain ownership of broker RPC and removal.
#[derive(Default, Clone)]
pub struct TradingInteractionHelper {
    drag: Option<OrderDrag>,
    price_snap: Option<PriceSnapFn>,
}

impl fmt::Debug for TradingInteractionHelper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TradingInteractionHelper")
            .field("dragging_order_id", &self.dragging_order_id())
            .field("has_price_snap", &self.price_snap.is_some())
            .finish()
    }
}

impl TradingInteractionHelper {
    /// Creates an idle trading interaction helper with no price snapper.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures an optional host price-snapping callback applied during order
    /// dragging (for example rounding to instrument tick size).
    ///
    /// Non-finite return values from `snap` are ignored and the raw cursor
    /// price is kept.
    pub fn set_price_snap(&mut self, snap: Option<Arc<dyn Fn(f64) -> f64 + Send + Sync>>) {
        self.price_snap = snap;
    }

    /// Returns `true` while a working order is being dragged.
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Returns the identifier of the order currently being dragged, if any.
    #[must_use]
    pub fn dragging_order_id(&self) -> Option<&str> {
        self.drag.as_ref().map(|d| d.order_id.as_str())
    }

    /// Returns the original price of the order when the active drag started,
    /// if any.
    #[must_use]
    pub fn dragging_original_price(&self) -> Option<f64> {
        self.drag.as_ref().map(|d| d.original_price)
    }

    /// Cancels any active order drag and restores its original price if the
    /// order still exists.
    ///
    /// Returns `Some(TradingAction::OrderMoveCancelled { .. })` when the order
    /// was still present and restored, or `None` if no drag was active or the
    /// order had been removed externally.
    pub fn cancel_drag(&mut self, trading: &mut TradingPrimitive) -> Option<TradingAction> {
        let drag = self.drag.take()?;
        let restored = restore_order_price(trading, &drag.order_id, drag.original_price);
        restored.then_some(TradingAction::OrderMoveCancelled {
            order_id: drag.order_id,
            original_price: drag.original_price,
        })
    }

    fn snap_price(&self, raw: f64) -> f64 {
        if let Some(ref snap) = self.price_snap {
            let candidate = snap(raw);
            if candidate.is_finite() {
                return candidate;
            }
        }
        raw
    }

    /// Processes a [`ChartPointerEvent`] against `trading`, returning both the
    /// [`PointerAction`] for chart capture/repaint and any emitted
    /// [`TradingAction`].
    pub fn handle_pointer_event(
        &mut self,
        event: &ChartPointerEvent,
        trading: &mut TradingPrimitive,
    ) -> (PointerAction, Option<TradingAction>) {
        if self.drag.is_some() {
            return match event.kind {
                PointerEventKind::Move => {
                    let order_id = self
                        .drag
                        .as_ref()
                        .map(|d| d.order_id.as_str())
                        .unwrap_or_default();
                    let Some(draggable) = trading
                        .orders()
                        .iter()
                        .find(|o| o.id == order_id)
                        .map(|o| o.draggable)
                    else {
                        self.drag = None;
                        return (PointerAction::Propagate, None);
                    };
                    if !trading.is_visible() || !trading.shows_orders() || !draggable {
                        let action = self.cancel_drag(trading);
                        return (PointerAction::Consume, action);
                    }
                    if event.pane.as_ref() == Some(&PaneId::Main)
                        && let Some(raw_price) = event.value.filter(|v| v.is_finite())
                    {
                        let snapped = self.snap_price(raw_price);
                        if let Some(mut order) =
                            trading.orders().iter().find(|o| o.id == order_id).cloned()
                        {
                            order.price = snapped;
                            let _ = trading.try_upsert_order(order);
                        }
                    }
                    (PointerAction::Consume, None)
                }
                PointerEventKind::Up => {
                    let order_id = self
                        .drag
                        .as_ref()
                        .map(|d| d.order_id.as_str())
                        .unwrap_or_default();
                    let existing = trading
                        .orders()
                        .iter()
                        .find(|o| o.id == order_id)
                        .map(|o| (o.draggable, o.price));
                    if let Some((draggable, _)) = existing
                        && (!trading.is_visible() || !trading.shows_orders() || !draggable)
                    {
                        let action = self.cancel_drag(trading);
                        return (PointerAction::Consume, action);
                    }
                    let Some(drag) = self.drag.take() else {
                        return (PointerAction::Propagate, None);
                    };
                    let action = existing
                        .map(|(_, new_price)| new_price)
                        .filter(|&new_price| !same_price(new_price, drag.original_price))
                        .map(|new_price| TradingAction::OrderMoved {
                            order_id: drag.order_id,
                            original_price: drag.original_price,
                            new_price,
                        });
                    (PointerAction::Consume, action)
                }
                PointerEventKind::ContextMenu => {
                    let action = self.cancel_drag(trading);
                    (PointerAction::Consume, action)
                }
                _ => (PointerAction::Consume, None),
            };
        }

        if event.kind != PointerEventKind::Down
            || event.button != Some(MouseButton::Left)
            || !trading.is_visible()
        {
            return (PointerAction::Propagate, None);
        }

        let Some(trading_hit) = event
            .hit
            .as_ref()
            .and_then(|(_, hit)| TradingHit::parse(hit))
        else {
            return (PointerAction::Propagate, None);
        };

        match trading_hit {
            TradingHit::OrderBody(id) => {
                if !trading.shows_orders() {
                    return (PointerAction::Propagate, None);
                }
                let Some(original_price) = trading
                    .orders()
                    .iter()
                    .find(|o| o.id == id && o.draggable)
                    .map(|o| o.price)
                else {
                    return (PointerAction::Propagate, None);
                };
                self.drag = Some(OrderDrag {
                    order_id: id.to_owned(),
                    original_price,
                });
                (PointerAction::Consume, None)
            }
            TradingHit::OrderCancel(id) => {
                if !trading.shows_orders()
                    || !trading.orders().iter().any(|o| o.id == id && o.cancellable)
                {
                    return (PointerAction::Propagate, None);
                }
                (
                    PointerAction::Consume,
                    Some(TradingAction::OrderCancelClicked {
                        order_id: id.to_owned(),
                    }),
                )
            }
            TradingHit::PositionClose(id) => {
                if !trading.shows_positions()
                    || !trading.positions().iter().any(|p| p.id == id && p.closable)
                {
                    return (PointerAction::Propagate, None);
                }
                (
                    PointerAction::Consume,
                    Some(TradingAction::PositionCloseClicked {
                        position_id: id.to_owned(),
                    }),
                )
            }
            TradingHit::PositionReverse(id) => {
                if !trading.shows_positions()
                    || !trading
                        .positions()
                        .iter()
                        .any(|p| p.id == id && p.reversible)
                {
                    return (PointerAction::Propagate, None);
                }
                (
                    PointerAction::Consume,
                    Some(TradingAction::PositionReverseClicked {
                        position_id: id.to_owned(),
                    }),
                )
            }
            TradingHit::PositionBody(_) | TradingHit::Execution(_) => {
                (PointerAction::Propagate, None)
            }
        }
    }

    /// Processes a [`KeyDownEvent`] against `trading`.
    ///
    /// Pressing `Escape` while dragging cancels the drag, restores the original
    /// price if the order still exists, and returns
    /// `(true, Some(TradingAction::OrderMoveCancelled { .. }))` (or
    /// `(true, None)` if the order was removed externally). Other keys return
    /// `(false, None)`.
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        trading: &mut TradingPrimitive,
    ) -> (bool, Option<TradingAction>) {
        if event.keystroke.key.as_str() == "escape" && self.is_dragging() {
            let action = self.cancel_drag(trading);
            return (true, action);
        }
        (false, None)
    }
}
