use std::sync::Arc;

use actix_web::{HttpResponse, web};

use crate::{app_state::AppState, installer_automation::InstallerAutomationConfigUpdate};

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.route(
        "/api/installer-automation",
        web::get().to(get_installer_automation),
    )
    .route(
        "/api/installer-automation",
        web::put().to(put_installer_automation),
    );
}

pub async fn get_installer_automation(state: web::Data<Arc<AppState>>) -> HttpResponse {
    HttpResponse::Ok().json(state.installer_automation_config().await)
}

pub async fn put_installer_automation(
    state: web::Data<Arc<AppState>>,
    request: web::Json<InstallerAutomationConfigUpdate>,
) -> HttpResponse {
    match state
        .update_installer_automation(request.into_inner())
        .await
    {
        Ok(response) => HttpResponse::Ok().json(response),
        Err(error) => HttpResponse::InternalServerError().body(error.to_string()),
    }
}
