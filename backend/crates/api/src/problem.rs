//! Errors as RFC 9457 Problem Details (`application/problem+json`).
//!
//! Every error response of the API has this shape:
//!
//! ```json
//! {
//!   "type": "urn:mlbpp:problem:validation_failed",
//!   "title": "The request contains invalid fields",
//!   "status": 400,
//!   "code": "validation_failed",
//!   "detail": "optional, human-readable, English",
//!   "errors": [{ "field": "code", "code": "format" }]
//! }
//! ```
//!
//! `code` is stable: clients translate it, and it never changes once
//! published. All codes live in [`ErrorCode`]; add new ones there. Generic
//! codes are plain (`not_found`); codes specific to a resource are prefixed
//! with it (`tenant.not_found`).
//!
//! The OpenAPI contract exports the catalog as the `ErrorCode` schema, and the
//! body as the `Problem` schema ([`ProblemBody`]), so clients can rely on both.

use std::borrow::Cow;
use std::fmt::Write as _;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::validation::FieldError;
use serde::{Serialize, Serializer};
use utoipa::ToSchema;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, Schema, Type};

/// Catalog of every error code of the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    // Generic request errors.
    BadRequest,
    ValidationFailed,
    InvalidJson,
    InvalidQuery,
    NotFound,
    MethodNotAllowed,
    RequestTimeout,
    Conflict,
    PreconditionFailed,
    PayloadTooLarge,
    UnsupportedMediaType,
    PreconditionRequired,
    TooManyRequests,
    Internal,
    // Authentication and access.
    Unauthenticated,
    Forbidden,
    CsrfInvalid,
    /// An API token that is malformed, unknown, expired or revoked.
    TokenInvalid,
    /// An API token without the scope of the operation.
    InsufficientScope,
    /// An operation of the web application only, called with an API token.
    SessionRequired,
    AuthInvalidCredentials,
    AuthResetTokenInvalid,
    AuthInvalidCode,
    AuthCodeRequired,
    MfaAlreadyEnabled,
    MfaNotStarted,
    MfaRequiredByPolicy,
    AuthSsoRequired,
    AuthOidcFailed,
    AuthOidcNoMember,
    AuthOidcEmailUnverified,
    AuthSwitchFailed,
    AuthSwitchSignIn,
    OidcProviderDuplicate,
    OidcProviderUnreachable,
    // Idempotency-Key header.
    IdempotencyKeyInvalid,
    IdempotencyKeyReused,
    IdempotencyKeyInFlight,
    // Resources.
    TenantNotFound,
    TenantSlugTaken,
    TenantConfirmationMismatch,
    TenantDeleteCurrent,
    TenantHasAdmin,
    ReferenceItemCodeTaken,
    InvitationInvalid,
    InvitationPending,
    InvitationAlreadyMember,
    InvitationClosed,
    MemberLastAdmin,
    GroupNameTaken,
    SavedFilterNameTaken,
    ResourceAccountTaken,
    TeamNameTaken,
    ThemeNameTaken,
    ThemeLimitReached,
    CapacityPatternDateTaken,
    CalendarExceptionDayTaken,
    AbsenceOverlap,
    AssignmentResourceTaken,
    AssignmentSegmentsOverlap,
    AssignmentOutsideIssueDates,
    /// The assignment takes a resource beyond its capacity plus tolerance.
    WorkloadOverload,
    /// A fixed time slot overlaps another booking of the resource (L11-US06).
    TimeSlotConflict,
    CalendarTenant,
    CalendarNameTaken,
    BoardNameTaken,
    BoardNoTransition,
    TransitionConditionNotMet,
    BoardNotScrum,
    SprintClosed,
    SprintNotFuture,
    SprintForeign,
    SprintSubtask,
    SprintNotActive,
    SprintActiveExists,
    SprintNotStarted,
    VersionNameTaken,
    VersionNotUnreleased,
    VersionNotReleased,
    ExportTooLarge,
    ExportNotReady,
    TenantExportInProgress,
    ImportSourceUnreachable,
    ImportWrongState,
    /// Another import run again from this site is not over.
    ImportAlreadyRunning,
    BulkTooMany,
    PermissionDenied,
    RoleLabelTaken,
    RoleInUse,
    AccountNoPassword,
    SessionCurrent,
    AccountReauthenticationRequired,
    AccountPasswordRequired,
    AccountPlatformAdmin,
    ExportPending,
    NodeKeyTaken,
    NodeCycle,
    NodeParentNotAllowed,
    NodeGrantExists,
    NodeConfidentialLockout,
    NodeArchived,
    NodeActiveChildren,
    NodeParentArchived,
    ConfigNameTaken,
    ConfigNoDraft,
    ConfigDefault,
    ConfigInUse,
    IssueTypeKeyTaken,
    IssueTypeCycle,
    IssueTypeSubtaskParent,
    IssueTypeLastType,
    IssueTypeOrphanSubtask,
    WorkflowKeyTaken,
    WorkflowInUse,
    WorkflowLast,
    WorkflowInvalid,
    AutomationInvalid,
    AutomationLimitReached,
    FieldKeyTaken,
    FieldUsedInFormula,
    FieldSystem,
    ExternalSourceNameTaken,
    ExternalSourceLimitReached,
    ExternalSourceInUse,
    ExternalSourceUnreadable,
    ScreenExists,
    ScreenGeneral,
    ScreenInUse,
    MappingIncomplete,
    ConfigMigrationRunning,
    ConfigMigrationRequired,
    IssueSubtaskMoves,
    IssueLinkExists,
    /// A dependency would close a cycle (L12-US04).
    IssueLinkCycle,
    AttachmentTooLarge,
    AttachmentQuotaExceeded,
    AttachmentNotUploaded,
    AttachmentNotScanned,
    StorageUnavailable,
    // Query language (L06).
    QueryInvalid,
    // Request portals (L13).
    PortalSlugTaken,
    PortalSlugLocked,
    PortalPublished,
    PortalLogoNotScanned,
    PortalOptionNotAllowed,
    PortalSignInRequired,
    PortalAccessDenied,
    PortalProjectLocked,
    RequestTypeLimit,
    DashboardLimit,
    ApiTokenLimit,
    /// A service account (L15-US04) calls what only a person has: watching,
    /// notification preferences, saved filters, dashboards, exports, time
    /// entries.
    ServiceAccountNotAllowed,
    ServiceAccountNameTaken,
    /// A token asked for a disabled service account.
    ServiceAccountDisabled,
    /// OAuth: an authorization request of an unknown client.
    OAuthInvalidClient,
    /// OAuth: an authorization request naming a redirect URI its client did
    /// not register; the user is not sent there.
    OAuthInvalidRedirectUri,
    GadgetLimit,
    ShareLimit,
    PortalInvitationPending,
    PortalInvitationAccepted,
    PortalInvitationClosed,
    PortalInvitationsNotAllowed,
    PortalLinkInvalid,
    PortalSignUpDisabled,
    PortalOrganizationSignIn,
    PortalAnonymousDisabled,
    PortalSubmissionRejected,
    CaptchaInvalid,
    PortalTrackingLinkInvalid,
}

impl ErrorCode {
    /// Every code, for documentation and the OpenAPI contract.
    pub const ALL: [Self; 169] = [
        Self::BadRequest,
        Self::ValidationFailed,
        Self::InvalidJson,
        Self::InvalidQuery,
        Self::NotFound,
        Self::MethodNotAllowed,
        Self::RequestTimeout,
        Self::Conflict,
        Self::PreconditionFailed,
        Self::PayloadTooLarge,
        Self::UnsupportedMediaType,
        Self::PreconditionRequired,
        Self::TooManyRequests,
        Self::Internal,
        Self::Unauthenticated,
        Self::Forbidden,
        Self::CsrfInvalid,
        Self::TokenInvalid,
        Self::InsufficientScope,
        Self::SessionRequired,
        Self::AuthInvalidCredentials,
        Self::AuthResetTokenInvalid,
        Self::AuthInvalidCode,
        Self::AuthCodeRequired,
        Self::MfaAlreadyEnabled,
        Self::MfaNotStarted,
        Self::MfaRequiredByPolicy,
        Self::AuthSsoRequired,
        Self::AuthOidcFailed,
        Self::AuthOidcNoMember,
        Self::AuthOidcEmailUnverified,
        Self::AuthSwitchFailed,
        Self::AuthSwitchSignIn,
        Self::OidcProviderDuplicate,
        Self::OidcProviderUnreachable,
        Self::IdempotencyKeyInvalid,
        Self::IdempotencyKeyReused,
        Self::IdempotencyKeyInFlight,
        Self::TenantNotFound,
        Self::TenantSlugTaken,
        Self::TenantConfirmationMismatch,
        Self::TenantDeleteCurrent,
        Self::TenantHasAdmin,
        Self::ReferenceItemCodeTaken,
        Self::InvitationInvalid,
        Self::InvitationPending,
        Self::InvitationAlreadyMember,
        Self::InvitationClosed,
        Self::MemberLastAdmin,
        Self::GroupNameTaken,
        Self::SavedFilterNameTaken,
        Self::ResourceAccountTaken,
        Self::TeamNameTaken,
        Self::ThemeNameTaken,
        Self::ThemeLimitReached,
        Self::CapacityPatternDateTaken,
        Self::CalendarExceptionDayTaken,
        Self::AbsenceOverlap,
        Self::AssignmentResourceTaken,
        Self::AssignmentSegmentsOverlap,
        Self::AssignmentOutsideIssueDates,
        Self::WorkloadOverload,
        Self::TimeSlotConflict,
        Self::CalendarTenant,
        Self::CalendarNameTaken,
        Self::BoardNameTaken,
        Self::BoardNoTransition,
        Self::TransitionConditionNotMet,
        Self::BoardNotScrum,
        Self::SprintClosed,
        Self::SprintNotFuture,
        Self::SprintForeign,
        Self::SprintSubtask,
        Self::SprintNotActive,
        Self::SprintActiveExists,
        Self::SprintNotStarted,
        Self::VersionNameTaken,
        Self::VersionNotUnreleased,
        Self::VersionNotReleased,
        Self::ExportTooLarge,
        Self::ExportNotReady,
        Self::TenantExportInProgress,
        Self::ImportSourceUnreachable,
        Self::ImportWrongState,
        Self::ImportAlreadyRunning,
        Self::BulkTooMany,
        Self::PermissionDenied,
        Self::RoleLabelTaken,
        Self::RoleInUse,
        Self::AccountNoPassword,
        Self::SessionCurrent,
        Self::AccountReauthenticationRequired,
        Self::AccountPasswordRequired,
        Self::AccountPlatformAdmin,
        Self::ExportPending,
        Self::NodeKeyTaken,
        Self::NodeCycle,
        Self::NodeParentNotAllowed,
        Self::NodeGrantExists,
        Self::NodeConfidentialLockout,
        Self::NodeArchived,
        Self::NodeActiveChildren,
        Self::NodeParentArchived,
        Self::ConfigNameTaken,
        Self::ConfigNoDraft,
        Self::ConfigDefault,
        Self::ConfigInUse,
        Self::IssueTypeKeyTaken,
        Self::IssueTypeCycle,
        Self::IssueTypeSubtaskParent,
        Self::IssueTypeLastType,
        Self::IssueTypeOrphanSubtask,
        Self::WorkflowKeyTaken,
        Self::WorkflowInUse,
        Self::WorkflowLast,
        Self::WorkflowInvalid,
        Self::AutomationInvalid,
        Self::AutomationLimitReached,
        Self::FieldKeyTaken,
        Self::FieldUsedInFormula,
        Self::ExternalSourceNameTaken,
        Self::ExternalSourceLimitReached,
        Self::ExternalSourceInUse,
        Self::ExternalSourceUnreadable,
        Self::FieldSystem,
        Self::ScreenExists,
        Self::ScreenGeneral,
        Self::ScreenInUse,
        Self::MappingIncomplete,
        Self::ConfigMigrationRunning,
        Self::ConfigMigrationRequired,
        Self::IssueSubtaskMoves,
        Self::IssueLinkExists,
        Self::IssueLinkCycle,
        Self::AttachmentTooLarge,
        Self::AttachmentQuotaExceeded,
        Self::AttachmentNotUploaded,
        Self::AttachmentNotScanned,
        Self::StorageUnavailable,
        Self::QueryInvalid,
        Self::PortalSlugTaken,
        Self::PortalSlugLocked,
        Self::PortalPublished,
        Self::PortalLogoNotScanned,
        Self::PortalOptionNotAllowed,
        Self::PortalSignInRequired,
        Self::PortalAccessDenied,
        Self::PortalProjectLocked,
        Self::RequestTypeLimit,
        Self::DashboardLimit,
        Self::ApiTokenLimit,
        Self::ServiceAccountNotAllowed,
        Self::ServiceAccountNameTaken,
        Self::ServiceAccountDisabled,
        Self::OAuthInvalidClient,
        Self::OAuthInvalidRedirectUri,
        Self::GadgetLimit,
        Self::ShareLimit,
        Self::PortalInvitationPending,
        Self::PortalInvitationAccepted,
        Self::PortalInvitationClosed,
        Self::PortalInvitationsNotAllowed,
        Self::PortalLinkInvalid,
        Self::PortalSignUpDisabled,
        Self::PortalOrganizationSignIn,
        Self::PortalAnonymousDisabled,
        Self::PortalSubmissionRejected,
        Self::CaptchaInvalid,
        Self::PortalTrackingLinkInvalid,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::ValidationFailed => "validation_failed",
            Self::InvalidJson => "invalid_json",
            Self::InvalidQuery => "invalid_query",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::RequestTimeout => "request_timeout",
            Self::Conflict => "conflict",
            Self::PreconditionFailed => "precondition_failed",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::PreconditionRequired => "precondition_required",
            Self::TooManyRequests => "too_many_requests",
            Self::Internal => "internal",
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::CsrfInvalid => "csrf.invalid",
            Self::TokenInvalid => "token.invalid",
            Self::InsufficientScope => "insufficient_scope",
            Self::SessionRequired => "session_required",
            Self::AuthInvalidCredentials => "auth.invalid_credentials",
            Self::AuthResetTokenInvalid => "auth.reset_token_invalid",
            Self::AuthInvalidCode => "auth.invalid_code",
            Self::AuthCodeRequired => "auth.code_required",
            Self::MfaAlreadyEnabled => "mfa.already_enabled",
            Self::MfaNotStarted => "mfa.not_started",
            Self::MfaRequiredByPolicy => "mfa.required_by_policy",
            Self::AuthSsoRequired => "auth.sso_required",
            Self::AuthOidcFailed => "auth.oidc_failed",
            Self::AuthOidcNoMember => "auth.oidc_no_member",
            Self::AuthOidcEmailUnverified => "auth.oidc_email_unverified",
            Self::AuthSwitchFailed => "auth.switch_failed",
            Self::AuthSwitchSignIn => "auth.switch_sign_in",
            Self::OidcProviderDuplicate => "oidc_provider.duplicate",
            Self::OidcProviderUnreachable => "oidc_provider.unreachable",
            Self::IdempotencyKeyInvalid => "idempotency_key.invalid",
            Self::IdempotencyKeyReused => "idempotency_key.reused",
            Self::IdempotencyKeyInFlight => "idempotency_key.in_flight",
            Self::TenantNotFound => "tenant.not_found",
            Self::TenantSlugTaken => "tenant.slug_taken",
            Self::TenantConfirmationMismatch => "tenant.confirmation_mismatch",
            Self::TenantDeleteCurrent => "tenant.delete_current",
            Self::TenantHasAdmin => "tenant.has_admin",
            Self::ReferenceItemCodeTaken => "reference_item.code_taken",
            Self::InvitationInvalid => "invitation.invalid",
            Self::InvitationPending => "invitation.pending",
            Self::InvitationAlreadyMember => "invitation.already_member",
            Self::InvitationClosed => "invitation.closed",
            Self::MemberLastAdmin => "member.last_admin",
            Self::GroupNameTaken => "group.name_taken",
            Self::SavedFilterNameTaken => "saved_filter.name_taken",
            Self::ResourceAccountTaken => "resource.account_taken",
            Self::TeamNameTaken => "team.name_taken",
            Self::ThemeNameTaken => "theme.name_taken",
            Self::ThemeLimitReached => "theme.limit_reached",
            Self::CapacityPatternDateTaken => "capacity_pattern.date_taken",
            Self::CalendarExceptionDayTaken => "calendar_exception.day_taken",
            Self::AbsenceOverlap => "absence.overlap",
            Self::AssignmentResourceTaken => "assignment.resource_taken",
            Self::AssignmentSegmentsOverlap => "assignment.segments_overlap",
            Self::AssignmentOutsideIssueDates => "assignment.outside_issue_dates",
            Self::WorkloadOverload => "workload.overload",
            Self::TimeSlotConflict => "time_slot.conflict",
            Self::CalendarTenant => "calendar.tenant",
            Self::CalendarNameTaken => "calendar.name_taken",
            Self::BoardNameTaken => "board.name_taken",
            Self::BoardNoTransition => "board.no_transition",
            Self::TransitionConditionNotMet => "transition.condition_not_met",
            Self::BoardNotScrum => "board.not_scrum",
            Self::SprintClosed => "sprint.closed",
            Self::SprintNotFuture => "sprint.not_future",
            Self::SprintForeign => "sprint.foreign",
            Self::SprintSubtask => "sprint.subtask",
            Self::SprintNotActive => "sprint.not_active",
            Self::SprintActiveExists => "sprint.active_exists",
            Self::SprintNotStarted => "sprint.not_started",
            Self::VersionNameTaken => "version.name_taken",
            Self::VersionNotUnreleased => "version.not_unreleased",
            Self::VersionNotReleased => "version.not_released",
            Self::ExportTooLarge => "export.too_large",
            Self::ExportNotReady => "export.not_ready",
            Self::TenantExportInProgress => "tenant_export.in_progress",
            Self::ImportSourceUnreachable => "import.source_unreachable",
            Self::ImportWrongState => "import.wrong_state",
            Self::ImportAlreadyRunning => "import.already_running",
            Self::BulkTooMany => "bulk.too_many",
            Self::PermissionDenied => "permission.denied",
            Self::RoleLabelTaken => "role.label_taken",
            Self::RoleInUse => "role.in_use",
            Self::AccountNoPassword => "account.no_password",
            Self::SessionCurrent => "session.current",
            Self::AccountReauthenticationRequired => "account.reauthentication_required",
            Self::AccountPasswordRequired => "account.password_required",
            Self::AccountPlatformAdmin => "account.platform_admin",
            Self::ExportPending => "export.pending",
            Self::NodeKeyTaken => "node.key_taken",
            Self::NodeCycle => "node.cycle",
            Self::NodeParentNotAllowed => "node.parent_not_allowed",
            Self::NodeGrantExists => "node.grant_exists",
            Self::NodeConfidentialLockout => "node.confidential_lockout",
            Self::NodeArchived => "node.archived",
            Self::NodeActiveChildren => "node.active_children",
            Self::NodeParentArchived => "node.parent_archived",
            Self::ConfigNameTaken => "config.name_taken",
            Self::ConfigNoDraft => "config.no_draft",
            Self::ConfigDefault => "config.default",
            Self::ConfigInUse => "config.in_use",
            Self::IssueTypeKeyTaken => "issue_type.key_taken",
            Self::IssueTypeCycle => "issue_type.cycle",
            Self::IssueTypeSubtaskParent => "issue_type.subtask_parent",
            Self::IssueTypeLastType => "issue_type.last_type",
            Self::IssueTypeOrphanSubtask => "issue_type.orphan_subtask",
            Self::WorkflowKeyTaken => "workflow.key_taken",
            Self::WorkflowInUse => "workflow.in_use",
            Self::WorkflowLast => "workflow.last",
            Self::WorkflowInvalid => "workflow.invalid",
            Self::AutomationInvalid => "automation.invalid",
            Self::AutomationLimitReached => "automation.limit_reached",
            Self::FieldKeyTaken => "config_field.key_taken",
            Self::FieldUsedInFormula => "config_field.used_in_formula",
            Self::ExternalSourceNameTaken => "external_source.name_taken",
            Self::ExternalSourceLimitReached => "external_source.limit_reached",
            Self::ExternalSourceInUse => "external_source.in_use",
            Self::ExternalSourceUnreadable => "external_source.unreadable",
            Self::FieldSystem => "config_field.system",
            Self::ScreenExists => "screen.exists",
            Self::ScreenGeneral => "screen.general",
            Self::ScreenInUse => "screen.in_use",
            Self::MappingIncomplete => "mapping_incomplete",
            Self::ConfigMigrationRunning => "config.migration_running",
            Self::ConfigMigrationRequired => "config.migration_required",
            Self::IssueSubtaskMoves => "issue.subtask_moves_with_parent",
            Self::IssueLinkExists => "issue_link.exists",
            Self::IssueLinkCycle => "issue_link.cycle",
            Self::AttachmentTooLarge => "attachment.too_large",
            Self::AttachmentQuotaExceeded => "attachment.quota_exceeded",
            Self::AttachmentNotUploaded => "attachment.not_uploaded",
            Self::AttachmentNotScanned => "attachment.not_scanned",
            Self::StorageUnavailable => "storage.unavailable",
            Self::QueryInvalid => "query.invalid",
            Self::PortalSlugTaken => "portal.slug_taken",
            Self::PortalSlugLocked => "portal.slug_locked",
            Self::PortalPublished => "portal.published",
            Self::PortalLogoNotScanned => "portal.logo_not_scanned",
            Self::PortalProjectLocked => "portal.project_locked",
            Self::RequestTypeLimit => "request_type.limit",
            Self::DashboardLimit => "dashboard.limit",
            Self::ApiTokenLimit => "api_token.limit",
            Self::ServiceAccountNotAllowed => "service_account.not_allowed",
            Self::ServiceAccountNameTaken => "service_account.name_taken",
            Self::ServiceAccountDisabled => "service_account.disabled",
            Self::OAuthInvalidClient => "oauth.invalid_client",
            Self::OAuthInvalidRedirectUri => "oauth.invalid_redirect_uri",
            Self::GadgetLimit => "dashboard.gadget_limit",
            Self::ShareLimit => "dashboard.share_limit",
            Self::PortalInvitationPending => "portal_invitation.pending",
            Self::PortalInvitationAccepted => "portal_invitation.accepted",
            Self::PortalInvitationClosed => "portal_invitation.closed",
            Self::PortalInvitationsNotAllowed => "portal.invitations_not_allowed",
            Self::PortalLinkInvalid => "portal.link_invalid",
            Self::PortalSignUpDisabled => "portal.sign_up_disabled",
            Self::PortalOrganizationSignIn => "portal.organization_sign_in",
            Self::PortalAnonymousDisabled => "portal.anonymous_disabled",
            Self::PortalSubmissionRejected => "portal.submission_rejected",
            Self::CaptchaInvalid => "captcha.invalid",
            Self::PortalTrackingLinkInvalid => "portal.tracking_link_invalid",
            Self::PortalOptionNotAllowed => "portal.option_not_allowed",
            Self::PortalSignInRequired => "portal.sign_in_required",
            Self::PortalAccessDenied => "portal.access_denied",
        }
    }

    pub const fn status(self) -> StatusCode {
        match self {
            Self::BadRequest
            | Self::ValidationFailed
            | Self::MappingIncomplete
            | Self::InvalidJson
            | Self::InvalidQuery
            | Self::QueryInvalid
            | Self::PortalOptionNotAllowed
            | Self::PortalLinkInvalid
            | Self::PortalSubmissionRejected
            | Self::CaptchaInvalid
            | Self::IdempotencyKeyInvalid
            | Self::AuthResetTokenInvalid
            | Self::TenantConfirmationMismatch
            | Self::AuthOidcFailed
            | Self::AuthSwitchFailed
            | Self::AuthSwitchSignIn
            | Self::OAuthInvalidClient
            | Self::OAuthInvalidRedirectUri
            | Self::InvitationInvalid => StatusCode::BAD_REQUEST,
            Self::Unauthenticated
            | Self::TokenInvalid
            | Self::AuthInvalidCredentials
            | Self::AuthInvalidCode
            | Self::AuthCodeRequired
            | Self::PortalSignInRequired => StatusCode::UNAUTHORIZED,
            Self::Forbidden
            | Self::PermissionDenied
            | Self::AccountReauthenticationRequired
            | Self::AccountPasswordRequired
            | Self::CsrfInvalid
            | Self::InsufficientScope
            | Self::SessionRequired
            | Self::AuthSsoRequired
            | Self::AuthOidcNoMember
            | Self::AuthOidcEmailUnverified
            | Self::PortalAccessDenied
            | Self::PortalSignUpDisabled
            | Self::PortalOrganizationSignIn
            | Self::PortalAnonymousDisabled
            | Self::PortalTrackingLinkInvalid
            | Self::ServiceAccountNotAllowed => StatusCode::FORBIDDEN,
            Self::OidcProviderUnreachable
            | Self::ImportSourceUnreachable
            | Self::ExternalSourceUnreadable => StatusCode::BAD_GATEWAY,
            Self::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            Self::NotFound | Self::TenantNotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::Conflict
            | Self::IdempotencyKeyInFlight
            | Self::ReferenceItemCodeTaken
            | Self::TenantSlugTaken
            | Self::TenantDeleteCurrent
            | Self::TenantHasAdmin
            | Self::MfaAlreadyEnabled
            | Self::MfaNotStarted
            | Self::MfaRequiredByPolicy
            | Self::OidcProviderDuplicate
            | Self::InvitationPending
            | Self::InvitationAlreadyMember
            | Self::InvitationClosed
            | Self::MemberLastAdmin
            | Self::GroupNameTaken
            | Self::SavedFilterNameTaken
            | Self::ResourceAccountTaken
            | Self::TeamNameTaken
            | Self::ThemeNameTaken
            | Self::ThemeLimitReached
            | Self::CapacityPatternDateTaken
            | Self::CalendarExceptionDayTaken
            | Self::AbsenceOverlap
            | Self::AssignmentResourceTaken
            | Self::AssignmentSegmentsOverlap
            | Self::AssignmentOutsideIssueDates
            | Self::WorkloadOverload
            | Self::TimeSlotConflict
            | Self::CalendarTenant
            | Self::CalendarNameTaken
            | Self::BoardNameTaken
            | Self::BoardNoTransition
            | Self::TransitionConditionNotMet
            | Self::BoardNotScrum
            | Self::SprintClosed
            | Self::SprintNotFuture
            | Self::SprintForeign
            | Self::SprintSubtask
            | Self::SprintNotActive
            | Self::SprintActiveExists
            | Self::SprintNotStarted
            | Self::VersionNameTaken
            | Self::VersionNotUnreleased
            | Self::VersionNotReleased
            | Self::ExportNotReady
            | Self::TenantExportInProgress
            | Self::ImportWrongState
            | Self::ImportAlreadyRunning
            | Self::RoleLabelTaken
            | Self::RoleInUse
            | Self::AccountNoPassword
            | Self::SessionCurrent
            | Self::AccountPlatformAdmin
            | Self::ExportPending
            | Self::NodeKeyTaken
            | Self::NodeCycle
            | Self::NodeParentNotAllowed
            | Self::NodeGrantExists
            | Self::NodeConfidentialLockout
            | Self::NodeArchived
            | Self::NodeActiveChildren
            | Self::NodeParentArchived
            | Self::ConfigNameTaken
            | Self::ConfigNoDraft
            | Self::ConfigDefault
            | Self::ConfigInUse
            | Self::IssueTypeKeyTaken
            | Self::IssueTypeCycle
            | Self::IssueTypeSubtaskParent
            | Self::IssueTypeLastType
            | Self::IssueTypeOrphanSubtask
            | Self::WorkflowKeyTaken
            | Self::WorkflowInUse
            | Self::WorkflowLast
            | Self::WorkflowInvalid
            | Self::AutomationInvalid
            | Self::AutomationLimitReached
            | Self::FieldKeyTaken
            | Self::FieldUsedInFormula
            | Self::ExternalSourceNameTaken
            | Self::ExternalSourceLimitReached
            | Self::ExternalSourceInUse
            | Self::FieldSystem
            | Self::ScreenExists
            | Self::ScreenGeneral
            | Self::ScreenInUse
            | Self::ConfigMigrationRunning
            | Self::ConfigMigrationRequired
            | Self::IssueSubtaskMoves
            | Self::IssueLinkExists
            | Self::IssueLinkCycle
            | Self::AttachmentNotUploaded
            | Self::AttachmentNotScanned
            | Self::PortalSlugTaken
            | Self::PortalSlugLocked
            | Self::PortalPublished
            | Self::PortalLogoNotScanned
            | Self::PortalProjectLocked
            | Self::RequestTypeLimit
            | Self::DashboardLimit
            | Self::ApiTokenLimit
            | Self::ServiceAccountNameTaken
            | Self::ServiceAccountDisabled
            | Self::GadgetLimit
            | Self::ShareLimit
            | Self::PortalInvitationPending
            | Self::PortalInvitationAccepted
            | Self::PortalInvitationClosed
            | Self::PortalInvitationsNotAllowed => StatusCode::CONFLICT,
            Self::PreconditionFailed => StatusCode::PRECONDITION_FAILED,
            Self::PayloadTooLarge | Self::AttachmentTooLarge | Self::AttachmentQuotaExceeded => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            Self::StorageUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::IdempotencyKeyReused | Self::ExportTooLarge | Self::BulkTooMany => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// English fallback, for logs and API users; the interface translates `code`.
    pub const fn title(self) -> &'static str {
        match self {
            Self::BadRequest => "The request is malformed",
            Self::ValidationFailed => "The request contains invalid fields",
            Self::InvalidJson => "The request body is not valid JSON for this operation",
            Self::InvalidQuery => "The query string is invalid",
            Self::NotFound => "Resource not found",
            Self::MethodNotAllowed => "Method not allowed on this resource",
            Self::RequestTimeout => "The request took too long",
            Self::Conflict => "The request conflicts with the current state",
            Self::PreconditionFailed => "The resource was modified in the meantime",
            Self::PayloadTooLarge => "The request body is too large",
            Self::UnsupportedMediaType => "Unsupported content type; send application/json",
            Self::PreconditionRequired => "This request needs an If-Match header",
            Self::TooManyRequests => {
                "Too many attempts, or a rate limit of the API reached; retry after the delay in Retry-After"
            }
            Self::Internal => "Internal server error",
            Self::Unauthenticated => "Sign-in required, or the session has ended",
            Self::Forbidden => "You are not allowed to do this",
            Self::CsrfInvalid => "Missing or invalid X-CSRF-Token header",
            Self::TokenInvalid => "Invalid, expired or revoked API token",
            Self::InsufficientScope => "The API token lacks the scope this operation requires",
            Self::SessionRequired => "Only available from the web application, not with an API token",
            Self::AuthInvalidCredentials => "Incorrect email or password",
            Self::AuthResetTokenInvalid => "This password reset link is invalid, expired or already used",
            Self::AuthInvalidCode => "Incorrect or already used verification code",
            Self::AuthCodeRequired => "This account signs in with a verification code too",
            Self::MfaAlreadyEnabled => "Two-step verification is already enabled",
            Self::MfaNotStarted => "Start two-step verification setup first",
            Self::MfaRequiredByPolicy => "The organization requires two-step verification",
            Self::AuthSsoRequired => "This organization signs its members in through its identity provider",
            Self::AuthOidcFailed => "Sign-in through the identity provider failed; try again",
            Self::AuthOidcNoMember => "No member of this organization has this account's email",
            Self::AuthOidcEmailUnverified => "The identity provider does not vouch for this account's email",
            Self::AuthSwitchFailed => "This switch link is invalid, expired or already used; sign in again",
            Self::AuthSwitchSignIn => {
                "Sign in to this organization: the sign-in of the one you come from does not apply here"
            }
            Self::OidcProviderDuplicate => "This identity provider is already configured",
            Self::OidcProviderUnreachable => "The identity provider cannot be reached or answered badly",
            Self::IdempotencyKeyInvalid => "The Idempotency-Key header is invalid",
            Self::IdempotencyKeyReused => "This Idempotency-Key was used for a different request",
            Self::IdempotencyKeyInFlight => "A request with this Idempotency-Key is still in progress",
            Self::TenantNotFound => "Tenant not found",
            Self::TenantSlugTaken => "Another tenant already has this slug",
            Self::TenantConfirmationMismatch => "Type the tenant's slug in `confirm` to delete it",
            Self::TenantDeleteCurrent => "The tenant you are signed in to cannot be deleted",
            Self::TenantHasAdmin => "This tenant has an admin, who manages its members",
            Self::ReferenceItemCodeTaken => "Another reference item already has this code",
            Self::InvitationInvalid => "This invitation link is invalid, expired or already used",
            Self::InvitationPending => "This email already has an open invitation; send it again instead",
            Self::InvitationAlreadyMember => "This email already belongs to a member of the tenant",
            Self::InvitationClosed => "This invitation was already accepted or revoked",
            Self::MemberLastAdmin => "The tenant needs at least one active tenant admin",
            Self::GroupNameTaken => "Another group already has this name",
            Self::SavedFilterNameTaken => "You already have a saved filter with this name",
            Self::ResourceAccountTaken => "This member is already linked to another resource",
            Self::TeamNameTaken => "Another team already has this name",
            Self::ThemeNameTaken => "Another theme already has this name",
            Self::ThemeLimitReached => "No more themes can be created",
            Self::CapacityPatternDateTaken => "The resource already has a capacity period starting that day",
            Self::CalendarExceptionDayTaken => "There is already an exception that day",
            Self::AbsenceOverlap => "Another absence of the resource takes a same half day",
            Self::AssignmentResourceTaken => "The resource is already assigned to this ticket",
            Self::AssignmentSegmentsOverlap => "Two segments of the assignment take a same day",
            Self::AssignmentOutsideIssueDates => "Segments must stay within the ticket's dates",
            Self::WorkloadOverload => "The assignment exceeds the resource's capacity",
            Self::TimeSlotConflict => "A time slot overlaps another booking of the resource",
            Self::CalendarTenant => "The tenant calendar is never deleted and keeps a holiday set",
            Self::CalendarNameTaken => "Another calendar already has this name",
            Self::BoardNameTaken => "This node already has a board with this name",
            Self::BoardNoTransition => "No transition of the workflow leads to this column",
            Self::TransitionConditionNotMet => "The ticket does not meet the condition of the transition",
            Self::BoardNotScrum => "Only a Scrum board has a backlog and sprints",
            Self::SprintClosed => "The sprint is closed",
            Self::SprintNotFuture => "Only a sprint not started yet can be deleted",
            Self::SprintForeign => "The ticket is planned in a sprint of another board",
            Self::SprintSubtask => "A sub-task follows its parent into sprints",
            Self::SprintNotActive => "The sprint is not active",
            Self::SprintActiveExists => "Another sprint of this board is active",
            Self::SprintNotStarted => "The sprint has not started yet",
            Self::VersionNameTaken => "This project already has a version with this name",
            Self::VersionNotUnreleased => "The version is released or archived already",
            Self::VersionNotReleased => "The version is not released",
            Self::ExportTooLarge => "The query finds more tickets than an export holds",
            Self::ExportNotReady => "The export is not ready",
            Self::TenantExportInProgress => "An export of the organization is already under way",
            Self::ImportSourceUnreachable => "The source of the import cannot be reached or answered badly",
            Self::ImportWrongState => "The import is at another step",
            Self::ImportAlreadyRunning => "An import of this site is already being run again",
            Self::BulkTooMany => "More tickets than a bulk action takes",
            Self::PermissionDenied => "You do not have the permission this needs",
            Self::RoleLabelTaken => "Another role already has this label",
            Self::RoleInUse => "Grants use this role: remove them first",
            Self::AccountNoPassword => "This account signs in through its organization: it has no password",
            Self::SessionCurrent => "This is the session of the request: sign out instead",
            Self::AccountReauthenticationRequired => {
                "Sign in again through your organization, then erase your account within 10 minutes"
            }
            Self::AccountPasswordRequired => {
                "This account also belongs to other organizations: set a password to erase it, or ask the platform administrator"
            }
            Self::AccountPlatformAdmin => {
                "A platform super admin cannot be erased: another one removes the role first"
            }
            Self::ExportPending => "The export is not ready yet",
            Self::NodeKeyTaken => "Another project of the organization has this key",
            Self::NodeCycle => "This link would make the node its own ancestor",
            Self::NodeParentNotAllowed => "This type of node cannot be attached under that parent",
            Self::NodeGrantExists => "They already have this role on this node",
            Self::NodeConfidentialLockout => {
                "You would lose your own access: get a role granted on the project itself first"
            }
            Self::NodeArchived => "This project is archived: it is read-only until it is restored",
            Self::NodeActiveChildren => {
                "This project still has active sub-projects: archive or detach them first"
            }
            Self::NodeParentArchived => "This project is under an archived project: restore that one first",
            Self::ConfigNameTaken => "Another project configuration already has this name",
            Self::ConfigNoDraft => "This configuration has no draft: nothing to publish or discard",
            Self::ConfigDefault => "The default configuration stays: new projects get it",
            Self::ConfigInUse => "Projects use this configuration: move them to another one first",
            Self::IssueTypeKeyTaken => "Another type of this configuration already has this identifier",
            Self::IssueTypeCycle => "A type cannot be its own ancestor",
            Self::IssueTypeSubtaskParent => "A sub-task type cannot be the parent of another type",
            Self::IssueTypeLastType => "A configuration keeps at least one type that is not a sub-task",
            Self::IssueTypeOrphanSubtask => "A sub-task type would have no parent type left: change it first",
            Self::WorkflowKeyTaken => {
                "Another workflow of this configuration, or status of this workflow, already has this identifier"
            }
            Self::WorkflowInUse => "Issue types follow this workflow: move them to another one first",
            Self::WorkflowLast => "A configuration keeps at least one workflow",
            Self::WorkflowInvalid => "Workflows of the draft cannot be published as they are: see errors",
            Self::AutomationInvalid => "Automations of the draft name what it no longer has: see errors",
            Self::AutomationLimitReached => "A configuration has 50 automations at most",
            Self::FieldKeyTaken => "Another field of this configuration already has this identifier",
            Self::FieldUsedInFormula => "The formulas of other fields read this one: see errors",
            Self::ExternalSourceNameTaken => "Another source already has this name",
            Self::ExternalSourceLimitReached => "The organization has as many sources as it can: 50",
            Self::ExternalSourceInUse => "Fields take their values from this source: see errors",
            Self::ExternalSourceUnreadable => "The source cannot be reached or gives no list of values",
            Self::FieldSystem => {
                "A system field keeps its label and options and cannot be removed; only its types and rules change"
            }
            Self::ScreenExists => "This type, or the configuration, already has a screen of this kind",
            Self::ScreenGeneral => "The general creation and view screens of a configuration stay",
            Self::ScreenInUse => "Transitions show this screen: give them another one first",
            Self::MappingIncomplete => {
                "Every removed status and type must be mapped to one the draft keeps: see errors"
            }
            Self::ConfigMigrationRunning => "A migration of this configuration is already under way",
            Self::ConfigMigrationRequired => {
                "Tickets use statuses or types the draft removes: map them through a migration first"
            }
            Self::IssueSubtaskMoves => "A sub-task moves with its parent: move the parent instead",
            Self::IssueLinkExists => "The two tickets already have this link",
            Self::IssueLinkCycle => "This dependency would close a cycle: a ticket would wait for itself",
            Self::AttachmentTooLarge => "The file is larger than the maximum allowed",
            Self::AttachmentQuotaExceeded => "The organization's storage quota would be exceeded",
            Self::AttachmentNotUploaded => "The file was not uploaded, or not whole",
            Self::AttachmentNotScanned => {
                "The file is not available: not scanned yet, or refused by the antivirus"
            }
            Self::StorageUnavailable => "The file storage is not available",
            Self::QueryInvalid => "The query cannot be run",
            Self::PortalSlugTaken => "Another portal of the organization has this address",
            Self::PortalSlugLocked => "The address of a published portal does not change: unpublish it first",
            Self::PortalPublished => "A published portal cannot be deleted: unpublish it first",
            Self::PortalLogoNotScanned => "The logo is still being uploaded or checked by the antivirus",
            Self::PortalProjectLocked => "The project of a portal with request types cannot change",
            Self::RequestTypeLimit => "This portal has the maximum number of request types",
            Self::DashboardLimit => "You have the maximum number of dashboards",
            Self::ApiTokenLimit => "You have the maximum number of active API tokens in this organization",
            Self::ServiceAccountNotAllowed => "A service account cannot do this: it is for people only",
            Self::ServiceAccountNameTaken => "Another service account already has this name",
            Self::ServiceAccountDisabled => "This service account is disabled",
            Self::OAuthInvalidClient => "This application is not registered in this organization",
            Self::OAuthInvalidRedirectUri => {
                "This application asked to return to an address it did not register"
            }
            Self::GadgetLimit => "This dashboard has the maximum number of gadgets",
            Self::ShareLimit => "This dashboard has the maximum number of shares",
            Self::PortalInvitationPending => {
                "This email has an open invitation to the portal: send it again instead"
            }
            Self::PortalInvitationAccepted => "This email accepted an invitation to the portal already",
            Self::PortalInvitationClosed => "This invitation is accepted or revoked: it cannot be sent again",
            Self::PortalInvitationsNotAllowed => "An internal portal takes no invitations",
            Self::PortalLinkInvalid => "This link is invalid, expired or already used",
            Self::PortalSignUpDisabled => "This portal does not take sign-ups",
            Self::PortalOrganizationSignIn => "Sign in with your organization account",
            Self::PortalAnonymousDisabled => "This portal does not take requests without an account",
            Self::PortalSubmissionRejected => "This request was rejected",
            Self::CaptchaInvalid => "The anti-spam check failed or expired: try again",
            Self::PortalTrackingLinkInvalid => "This tracking link is invalid or no longer works",
            Self::PortalOptionNotAllowed => {
                "An option the portal's visibility does not allow is on: see errors"
            }
            Self::PortalSignInRequired => "Sign in to open this portal",
            Self::PortalAccessDenied => "Your account does not give access to this portal",
        }
    }

    /// Code of a framework-generated error response with this status, if any.
    pub fn for_status(status: StatusCode) -> Option<Self> {
        match status {
            StatusCode::BAD_REQUEST => Some(Self::BadRequest),
            StatusCode::NOT_FOUND => Some(Self::NotFound),
            StatusCode::METHOD_NOT_ALLOWED => Some(Self::MethodNotAllowed),
            StatusCode::REQUEST_TIMEOUT => Some(Self::RequestTimeout),
            StatusCode::PAYLOAD_TOO_LARGE => Some(Self::PayloadTooLarge),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Some(Self::UnsupportedMediaType),
            StatusCode::TOO_MANY_REQUESTS => Some(Self::TooManyRequests),
            s if s.is_server_error() => Some(Self::Internal),
            _ => None,
        }
    }
}

/// An error returned by a handler or an extractor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: ErrorCode,
    /// Explanation specific to this occurrence. Never put internal details here.
    pub detail: Option<String>,
    /// Field-level errors, for `validation_failed` and similar.
    pub errors: Vec<FieldError>,
    /// Sent as `Retry-After` (whole seconds), for `too_many_requests`.
    pub retry_after: Option<std::time::Duration>,
    /// Where and why a query of the language was refused, for `query.invalid`.
    pub query: Option<Box<QueryProblem>>,
    /// The days overloaded, for `workload.overload`.
    pub overload: Option<Box<OverloadProblem>>,
    /// The slots overlapping, for `time_slot.conflict`.
    pub slots: Option<Box<SlotProblem>>,
    /// What is not met of the condition of a transition.
    pub conditions: Vec<String>,
}

/// A fixed time slot of a series overlapping another booking of its
/// resource (L11-US06).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SlotConflict)]
pub struct SlotConflict {
    /// The occurrence's day, local to the series.
    #[schema(value_type = String, format = Date, example = "2026-11-19")]
    pub date: time::Date,
    /// Its slot, local to the series (`HH:MM`).
    #[schema(example = "14:00")]
    pub start: String,
    #[schema(example = "18:00")]
    pub end: String,
    pub resource_id: infra::uuid::Uuid,
    #[schema(example = "Camille Martin")]
    pub resource_name: String,
    /// It overlaps a booking of a project the member does not see: only its
    /// times show, as busy time; its summary is empty and its ids left out.
    pub busy: bool,
    /// What it overlaps: a ticket's or another series' summary; empty when
    /// `busy`.
    #[schema(example = "Architecture review")]
    pub with_summary: String,
    /// The ticket booked, if it is one…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_issue_id: Option<infra::uuid::Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "RUN-42")]
    pub with_issue_key: Option<String>,
    /// …and the series it comes from, if any (an occurrence to come has
    /// no ticket yet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_series_id: Option<infra::uuid::Uuid>,
    /// When the booking overlapped starts and ends.
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub with_starts_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub with_ends_at: time::OffsetDateTime,
}

/// Why a series was refused (`time_slot.conflict`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SlotProblem)]
pub struct SlotProblem {
    /// The slots overlapping, by date; 100 at most.
    pub conflicts: Vec<SlotConflict>,
    /// All of them.
    pub conflict_count: usize,
}

/// A day over the limit of a resource (L08-US03).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OverloadDay)]
pub struct OverloadDay {
    /// A local date of the resource.
    #[schema(value_type = String, format = Date, example = "2026-11-18")]
    pub date: time::Date,
    /// Minutes planned that day: the other assignments and this one.
    #[schema(example = 480)]
    pub planned_minutes: u32,
    /// Minutes of capacity that day, absences deducted.
    #[schema(example = 420)]
    pub available_minutes: u32,
    /// Minutes allowed: the capacity plus the tenant's tolerance.
    #[schema(example = 420)]
    pub limit_minutes: u32,
    /// The resource, when the write loads several (a recurring series,
    /// L11-US03); absent for an assignment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<infra::uuid::Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_name: Option<String>,
}

/// Why an assignment was refused (`workload.overload`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OverloadProblem)]
pub struct OverloadProblem {
    /// The days overloaded, by date.
    pub days: Vec<OverloadDay>,
    /// The member may force it (`force: true`): "Force overload" permission.
    pub forceable: bool,
}

/// Where and why a query of the language was refused (`query.invalid`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    as = QueryProblem,
    example = json!({"reason": "syntax", "position": 9, "length": 0, "expected": ["a value"], "found": null})
)]
pub struct QueryProblem {
    /// Stable: `syntax`, `unterminated_string`, `invalid_character`,
    /// `invalid_number`, `unknown_field`, `unknown_function`,
    /// `wrong_arguments`, `operator_not_allowed`, `value_not_allowed`,
    /// `invalid_date`, `unknown_priority`, `not_sortable`, `unsupported`,
    /// `too_long`, `too_deep`, `too_many_clauses`, `too_many_values`,
    /// `too_many_order_keys`.
    #[schema(example = "syntax")]
    pub reason: &'static str,
    /// Where it went wrong: a character offset from 0.
    pub position: usize,
    /// How many characters, from `position` (0 at the end of the query).
    pub length: usize,
    /// What could come at `position`, for `syntax`: `a field`, `a value`,
    /// `a text`, `the end of the query`, or a keyword or symbol as written
    /// (`AND`, `)`, `ORDER BY`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false)]
    pub expected: Vec<&'static str>,
    /// What came instead, as written; `null` at the end of the query.
    #[schema(required = true)]
    pub found: Option<String>,
    /// The field concerned, for the errors about a field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The operators the field takes, for `operator_not_allowed`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false)]
    pub allowed: Vec<String>,
}

impl Problem {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            detail: None,
            errors: Vec::new(),
            retry_after: None,
            query: None,
            overload: None,
            slots: None,
            conditions: Vec::new(),
        }
    }

    /// `query.invalid`, telling where and why.
    pub fn query(query: QueryProblem, detail: impl Into<String>) -> Self {
        Self {
            query: Some(Box::new(query)),
            ..Self::new(ErrorCode::QueryInvalid).with_detail(detail)
        }
    }

    /// `workload.overload`, listing the days.
    pub fn overload(overload: OverloadProblem, detail: impl Into<String>) -> Self {
        Self {
            overload: Some(Box::new(overload)),
            ..Self::new(ErrorCode::WorkloadOverload).with_detail(detail)
        }
    }

    /// `time_slot.conflict`, listing the slots overlapping.
    pub fn slots(slots: SlotProblem, detail: impl Into<String>) -> Self {
        Self {
            slots: Some(Box::new(slots)),
            ..Self::new(ErrorCode::TimeSlotConflict).with_detail(detail)
        }
    }

    /// Lists what is not met of the condition of a transition, in the
    /// language of the request.
    pub fn with_conditions(mut self, conditions: Vec<String>) -> Self {
        self.conditions = conditions;
        self
    }

    /// Adds a `Retry-After` header (at least one second).
    pub fn with_retry_after(mut self, delay: std::time::Duration) -> Self {
        self.retry_after = Some(delay);
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn with_errors(mut self, errors: Vec<FieldError>) -> Self {
        self.errors = errors;
        self
    }

    /// `validation_failed` with the given field errors.
    pub fn validation(errors: Vec<FieldError>) -> Self {
        Self::new(ErrorCode::ValidationFailed).with_errors(errors)
    }

    /// Logs `err` with its details and returns a generic 500: the client
    /// never sees internal messages.
    pub fn internal(err: &dyn std::error::Error) -> Self {
        tracing::error!(error = %err, "internal error");
        Self::new(ErrorCode::Internal)
    }
}

impl From<ErrorCode> for Problem {
    fn from(code: ErrorCode) -> Self {
        Self::new(code)
    }
}

impl From<infra::sqlx::Error> for Problem {
    fn from(err: infra::sqlx::Error) -> Self {
        Self::internal(&err)
    }
}

impl From<infra::tickets::ContentError> for Problem {
    fn from(err: infra::tickets::ContentError) -> Self {
        match err {
            infra::tickets::ContentError::NotFound => Self::new(ErrorCode::NotFound),
            infra::tickets::ContentError::Database(e) => Self::internal(&e),
        }
    }
}

impl From<infra::storage::StorageError> for Problem {
    fn from(err: infra::storage::StorageError) -> Self {
        tracing::error!(error = %err, "storage error");
        Self::new(ErrorCode::StorageUnavailable)
    }
}

impl From<infra::valkey::ValkeyError> for Problem {
    fn from(err: infra::valkey::ValkeyError) -> Self {
        Self::internal(&err)
    }
}

impl From<tokio::task::JoinError> for Problem {
    fn from(err: tokio::task::JoinError) -> Self {
        Self::internal(&err)
    }
}

impl Serialize for ErrorCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// The `ErrorCode` schema of the contract: a string enum built from
/// [`ErrorCode::ALL`], with the status and title of each code.
impl utoipa::PartialSchema for ErrorCode {
    fn schema() -> RefOr<Schema> {
        let mut description = String::from(
            "Stable error code of a Problem Details response. Clients translate it; \
             it never changes once published.\n\n| Code | Status | Title |\n| --- | --- | --- |\n",
        );
        for code in Self::ALL {
            let _ = writeln!(
                description,
                "| `{}` | {} | {} |",
                code.as_str(),
                code.status().as_u16(),
                code.title()
            );
        }
        ObjectBuilder::new()
            .schema_type(Type::String)
            .enum_values(Some(Self::ALL.map(Self::as_str)))
            .description(Some(description))
            .into()
    }
}

impl ToSchema for ErrorCode {
    fn name() -> Cow<'static, str> {
        Cow::Borrowed("ErrorCode")
    }
}

/// Body of every error response (`application/problem+json`).
#[derive(Debug, Serialize, ToSchema)]
#[schema(
    as = Problem,
    example = json!({
        "type": "urn:mlbpp:problem:validation_failed",
        "title": "The request contains invalid fields",
        "status": 400,
        "code": "validation_failed",
        "errors": [{ "field": "code", "code": "format" }]
    })
)]
pub struct ProblemBody<'a> {
    /// `urn:mlbpp:problem:<code>`.
    #[serde(rename = "type")]
    #[schema(example = "urn:mlbpp:problem:not_found")]
    pub kind: String,
    /// English summary of the code; the interface translates `code` instead.
    pub title: &'static str,
    /// HTTP status, repeated from the response.
    #[schema(example = 404)]
    pub status: u16,
    pub code: ErrorCode,
    /// Explanation of this occurrence, in English.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'a str>,
    /// Invalid fields, for `validation_failed` and similar codes.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    #[schema(required = false)]
    pub errors: Vec<FieldErrorBody<'a>>,
    /// For `query.invalid`: where and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<&'a QueryProblem>,
    /// For `workload.overload`: the days and whether the member may force it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overload: Option<&'a OverloadProblem>,
    /// For `time_slot.conflict`: the slots overlapping.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slots: Option<&'a SlotProblem>,
    /// For a transition refused by its condition (`permission.denied`,
    /// `transition.condition_not_met`): each thing that should hold and does
    /// not, in the language of the request.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    #[schema(required = false)]
    pub conditions: &'a [String],
}

/// One invalid field of a request.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = FieldError)]
pub struct FieldErrorBody<'a> {
    /// Path of the field as sent, e.g. `code` or `labelTranslations.fr`.
    #[schema(example = "code")]
    pub field: &'a str,
    /// Stable code the client translates, e.g. `required`, `format`,
    /// `length`, `too_long`, `out_of_range`, `taken`, `unsupported_locale`,
    /// `unknown_field`.
    #[schema(example = "format")]
    pub code: &'static str,
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let code = self.code;
        let body = ProblemBody {
            kind: format!("urn:mlbpp:problem:{}", code.as_str()),
            title: code.title(),
            status: code.status().as_u16(),
            code,
            detail: self.detail.as_deref(),
            errors: self
                .errors
                .iter()
                .map(|e| FieldErrorBody {
                    field: &e.field,
                    code: e.code,
                })
                .collect(),
            query: self.query.as_deref(),
            overload: self.overload.as_deref(),
            slots: self.slots.as_deref(),
            conditions: &self.conditions,
        };
        let mut response = (code.status(), axum::Json(body)).into_response();
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON));
        if let Some(delay) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(delay.as_secs().max(1)));
        }
        response
    }
}

pub const PROBLEM_JSON: &str = "application/problem+json";

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use std::collections::HashSet;

    async fn json(problem: Problem) -> (StatusCode, String, serde_json::Value) {
        let res = problem.into_response();
        let status = res.status();
        let content_type = res.headers()[header::CONTENT_TYPE].to_str().unwrap().to_owned();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, content_type, serde_json::from_slice(&bytes).unwrap())
    }

    #[test]
    fn every_code_is_unique_and_has_a_status_and_title() {
        let mut seen = HashSet::new();
        for code in ErrorCode::ALL {
            assert!(seen.insert(code.as_str()), "duplicate code {}", code.as_str());
            assert!(code.status().is_client_error() || code.status().is_server_error());
            assert!(!code.title().is_empty());
            assert!(
                code.as_str()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c == '.'),
                "{}",
                code.as_str()
            );
        }
    }

    #[test]
    fn every_code_maps_to_the_expected_status() {
        let expected: [(ErrorCode, u16); 162] = [
            (ErrorCode::BadRequest, 400),
            (ErrorCode::ValidationFailed, 400),
            (ErrorCode::InvalidJson, 400),
            (ErrorCode::InvalidQuery, 400),
            (ErrorCode::NotFound, 404),
            (ErrorCode::MethodNotAllowed, 405),
            (ErrorCode::RequestTimeout, 408),
            (ErrorCode::Conflict, 409),
            (ErrorCode::PreconditionFailed, 412),
            (ErrorCode::PayloadTooLarge, 413),
            (ErrorCode::UnsupportedMediaType, 415),
            (ErrorCode::PreconditionRequired, 428),
            (ErrorCode::TooManyRequests, 429),
            (ErrorCode::Internal, 500),
            (ErrorCode::Unauthenticated, 401),
            (ErrorCode::Forbidden, 403),
            (ErrorCode::CsrfInvalid, 403),
            (ErrorCode::TokenInvalid, 401),
            (ErrorCode::InsufficientScope, 403),
            (ErrorCode::SessionRequired, 403),
            (ErrorCode::AuthInvalidCredentials, 401),
            (ErrorCode::AuthResetTokenInvalid, 400),
            (ErrorCode::AuthInvalidCode, 401),
            (ErrorCode::AuthCodeRequired, 401),
            (ErrorCode::MfaAlreadyEnabled, 409),
            (ErrorCode::MfaNotStarted, 409),
            (ErrorCode::MfaRequiredByPolicy, 409),
            (ErrorCode::AuthSsoRequired, 403),
            (ErrorCode::AuthOidcFailed, 400),
            (ErrorCode::AuthOidcNoMember, 403),
            (ErrorCode::AuthOidcEmailUnverified, 403),
            (ErrorCode::AuthSwitchFailed, 400),
            (ErrorCode::AuthSwitchSignIn, 400),
            (ErrorCode::OidcProviderDuplicate, 409),
            (ErrorCode::OidcProviderUnreachable, 502),
            (ErrorCode::IdempotencyKeyInvalid, 400),
            (ErrorCode::IdempotencyKeyReused, 422),
            (ErrorCode::IdempotencyKeyInFlight, 409),
            (ErrorCode::TenantNotFound, 404),
            (ErrorCode::TenantSlugTaken, 409),
            (ErrorCode::TenantConfirmationMismatch, 400),
            (ErrorCode::TenantDeleteCurrent, 409),
            (ErrorCode::TenantHasAdmin, 409),
            (ErrorCode::ReferenceItemCodeTaken, 409),
            (ErrorCode::InvitationInvalid, 400),
            (ErrorCode::InvitationPending, 409),
            (ErrorCode::InvitationAlreadyMember, 409),
            (ErrorCode::InvitationClosed, 409),
            (ErrorCode::MemberLastAdmin, 409),
            (ErrorCode::GroupNameTaken, 409),
            (ErrorCode::SavedFilterNameTaken, 409),
            (ErrorCode::ThemeNameTaken, 409),
            (ErrorCode::ThemeLimitReached, 409),
            (ErrorCode::BoardNameTaken, 409),
            (ErrorCode::BoardNoTransition, 409),
            (ErrorCode::TransitionConditionNotMet, 409),
            (ErrorCode::BoardNotScrum, 409),
            (ErrorCode::SprintClosed, 409),
            (ErrorCode::SprintNotFuture, 409),
            (ErrorCode::SprintForeign, 409),
            (ErrorCode::SprintSubtask, 409),
            (ErrorCode::SprintNotActive, 409),
            (ErrorCode::SprintActiveExists, 409),
            (ErrorCode::SprintNotStarted, 409),
            (ErrorCode::VersionNameTaken, 409),
            (ErrorCode::VersionNotUnreleased, 409),
            (ErrorCode::VersionNotReleased, 409),
            (ErrorCode::ExportTooLarge, 422),
            (ErrorCode::ExportNotReady, 409),
            (ErrorCode::TenantExportInProgress, 409),
            (ErrorCode::ImportSourceUnreachable, 502),
            (ErrorCode::ImportWrongState, 409),
            (ErrorCode::ImportAlreadyRunning, 409),
            (ErrorCode::BulkTooMany, 422),
            (ErrorCode::PermissionDenied, 403),
            (ErrorCode::RoleLabelTaken, 409),
            (ErrorCode::RoleInUse, 409),
            (ErrorCode::AccountNoPassword, 409),
            (ErrorCode::SessionCurrent, 409),
            (ErrorCode::AccountReauthenticationRequired, 403),
            (ErrorCode::AccountPasswordRequired, 403),
            (ErrorCode::AccountPlatformAdmin, 409),
            (ErrorCode::ExportPending, 409),
            (ErrorCode::NodeKeyTaken, 409),
            (ErrorCode::NodeCycle, 409),
            (ErrorCode::NodeParentNotAllowed, 409),
            (ErrorCode::NodeGrantExists, 409),
            (ErrorCode::NodeConfidentialLockout, 409),
            (ErrorCode::NodeArchived, 409),
            (ErrorCode::NodeActiveChildren, 409),
            (ErrorCode::NodeParentArchived, 409),
            (ErrorCode::ConfigNameTaken, 409),
            (ErrorCode::ConfigNoDraft, 409),
            (ErrorCode::ConfigDefault, 409),
            (ErrorCode::ConfigInUse, 409),
            (ErrorCode::IssueTypeKeyTaken, 409),
            (ErrorCode::IssueTypeCycle, 409),
            (ErrorCode::IssueTypeSubtaskParent, 409),
            (ErrorCode::IssueTypeLastType, 409),
            (ErrorCode::IssueTypeOrphanSubtask, 409),
            (ErrorCode::WorkflowKeyTaken, 409),
            (ErrorCode::WorkflowInUse, 409),
            (ErrorCode::WorkflowLast, 409),
            (ErrorCode::WorkflowInvalid, 409),
            (ErrorCode::AutomationInvalid, 409),
            (ErrorCode::AutomationLimitReached, 409),
            (ErrorCode::FieldKeyTaken, 409),
            (ErrorCode::FieldUsedInFormula, 409),
            (ErrorCode::ExternalSourceNameTaken, 409),
            (ErrorCode::ExternalSourceLimitReached, 409),
            (ErrorCode::ExternalSourceInUse, 409),
            (ErrorCode::ExternalSourceUnreadable, 502),
            (ErrorCode::FieldSystem, 409),
            (ErrorCode::ScreenExists, 409),
            (ErrorCode::ScreenGeneral, 409),
            (ErrorCode::ScreenInUse, 409),
            (ErrorCode::MappingIncomplete, 400),
            (ErrorCode::ConfigMigrationRunning, 409),
            (ErrorCode::ConfigMigrationRequired, 409),
            (ErrorCode::IssueSubtaskMoves, 409),
            (ErrorCode::IssueLinkExists, 409),
            (ErrorCode::IssueLinkCycle, 409),
            (ErrorCode::AttachmentTooLarge, 413),
            (ErrorCode::AttachmentQuotaExceeded, 413),
            (ErrorCode::AttachmentNotUploaded, 409),
            (ErrorCode::AttachmentNotScanned, 409),
            (ErrorCode::StorageUnavailable, 503),
            (ErrorCode::QueryInvalid, 400),
            (ErrorCode::PortalSlugTaken, 409),
            (ErrorCode::PortalSlugLocked, 409),
            (ErrorCode::PortalPublished, 409),
            (ErrorCode::PortalLogoNotScanned, 409),
            (ErrorCode::PortalOptionNotAllowed, 400),
            (ErrorCode::PortalSignInRequired, 401),
            (ErrorCode::PortalAccessDenied, 403),
            (ErrorCode::PortalProjectLocked, 409),
            (ErrorCode::RequestTypeLimit, 409),
            (ErrorCode::DashboardLimit, 409),
            (ErrorCode::ApiTokenLimit, 409),
            (ErrorCode::ServiceAccountNotAllowed, 403),
            (ErrorCode::ServiceAccountNameTaken, 409),
            (ErrorCode::ServiceAccountDisabled, 409),
            (ErrorCode::OAuthInvalidClient, 400),
            (ErrorCode::OAuthInvalidRedirectUri, 400),
            (ErrorCode::GadgetLimit, 409),
            (ErrorCode::ShareLimit, 409),
            (ErrorCode::PortalInvitationPending, 409),
            (ErrorCode::PortalInvitationAccepted, 409),
            (ErrorCode::PortalInvitationClosed, 409),
            (ErrorCode::PortalInvitationsNotAllowed, 409),
            (ErrorCode::PortalLinkInvalid, 400),
            (ErrorCode::PortalSignUpDisabled, 403),
            (ErrorCode::PortalOrganizationSignIn, 403),
            (ErrorCode::PortalAnonymousDisabled, 403),
            (ErrorCode::PortalSubmissionRejected, 400),
            (ErrorCode::CaptchaInvalid, 400),
            (ErrorCode::PortalTrackingLinkInvalid, 403),
            (ErrorCode::AssignmentResourceTaken, 409),
            (ErrorCode::AssignmentSegmentsOverlap, 409),
            (ErrorCode::AssignmentOutsideIssueDates, 409),
            (ErrorCode::WorkloadOverload, 409),
            (ErrorCode::TimeSlotConflict, 409),
        ];
        for (code, status) in expected {
            assert_eq!(code.status().as_u16(), status, "{}", code.as_str());
        }
    }

    #[tokio::test]
    async fn renders_minimal_problem_json() {
        let (status, content_type, body) = json(Problem::new(ErrorCode::TenantNotFound)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(content_type, PROBLEM_JSON);
        assert_eq!(
            body,
            serde_json::json!({
                "type": "urn:mlbpp:problem:tenant.not_found",
                "title": "Tenant not found",
                "status": 404,
                "code": "tenant.not_found"
            })
        );
    }

    #[tokio::test]
    async fn renders_detail_and_field_errors() {
        let problem = Problem::validation(vec![FieldError::new("code", "format")]).with_detail("see errors");
        let (status, _, body) = json(problem).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["detail"], "see errors");
        assert_eq!(
            body["errors"],
            serde_json::json!([{ "field": "code", "code": "format" }])
        );
    }

    #[tokio::test]
    async fn too_many_requests_says_when_to_retry() {
        let res = Problem::new(ErrorCode::TooManyRequests)
            .with_retry_after(std::time::Duration::from_millis(90_500))
            .into_response();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "90");
        let res = Problem::new(ErrorCode::TooManyRequests)
            .with_retry_after(std::time::Duration::ZERO)
            .into_response();
        assert_eq!(res.headers()[header::RETRY_AFTER], "1", "never 0");
        assert!(
            !Problem::new(ErrorCode::NotFound)
                .into_response()
                .headers()
                .contains_key(header::RETRY_AFTER)
        );
    }

    #[test]
    fn database_errors_become_generic_internal_problems() {
        let problem = Problem::from(infra::sqlx::Error::PoolTimedOut);
        assert_eq!(problem, Problem::new(ErrorCode::Internal));
    }

    #[test]
    fn framework_statuses_have_codes() {
        assert_eq!(
            ErrorCode::for_status(StatusCode::PAYLOAD_TOO_LARGE),
            Some(ErrorCode::PayloadTooLarge)
        );
        assert_eq!(
            ErrorCode::for_status(StatusCode::BAD_GATEWAY),
            Some(ErrorCode::Internal)
        );
        assert_eq!(ErrorCode::for_status(StatusCode::IM_A_TEAPOT), None);
    }
}
