//! Уведомления через `UserNotificationListener`.
//!
//! Событие `NotificationChanged` у приложения без package identity падает с ошибкой
//! 0x80070490, поэтому до упаковки в MSIX остается опрос `GetNotificationsAsync`.
//!
//! TODO:
//! - `RequestAccessAsync` из потока UI, если доступ еще не выдан;
//! - опрос и сравнение с прошлым списком по `UserNotification.Id()`;
//! - скрытие системных баннеров (этот API их только читает, см. docs/spec.md).

use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus as Access,
};
use windows::core::Result;

use crate::Emitter;

pub(super) fn run(_emitter: &Emitter) -> Result<()> {
    let access = UserNotificationListener::Current()?.GetAccessStatus()?;
    if access == Access::Allowed {
        tracing::info!("доступ к уведомлениям есть");
    } else {
        tracing::warn!(status = access.0, "нет доступа к уведомлениям");
    }
    Ok(())
}
