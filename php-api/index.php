<?php
declare(strict_types=1);
/* TETHERLAB PHP API front controller (InfinityFree / any PHP 8 + MySQL host).
   Deploy this directory as /api/ (see README.md); .htaccess rewrites all
   /api/* requests here. Route paths/methods match packages/shared client.ts
   exactly, plus GET /events/poll and POST /payments/webhook/{provider}. */

require __DIR__ . '/lib/core.php';
require __DIR__ . '/lib/domain.php';
require __DIR__ . '/lib/schema.php';
require __DIR__ . '/lib/uploads.php';
require __DIR__ . '/lib/handlers.php';
require __DIR__ . '/lib/admin.php';

tl_security_headers();
tl_cors();

if (($_SERVER['REQUEST_METHOD'] ?? 'GET') === 'OPTIONS') {
    http_response_code(204);
    exit;
}

/** Normalize request path to the API route (strip /api or index.php prefix). */
function tl_route_path(): string {
    $path = (string)parse_url($_SERVER['REQUEST_URI'] ?? '/', PHP_URL_PATH);
    $path = '/' . trim(urldecode($path), '/');
    $base = trim((string)tl_cfg('base_path', ''), '/');
    if ($base !== '' && ($path === "/$base" || str_starts_with($path, "/$base/"))) {
        $path = substr($path, strlen($base) + 1) ?: '/';
    } elseif (preg_match('#^(?:.*/)?index\.php(/.*)?$#', $path, $m)) {
        $path = $m[1] ?? '/';
    } elseif (preg_match('#^(?:.*/)?api(/.*)?$#', $path, $m)) {
        $path = $m[1] ?? '/';
    }
    $path = rtrim($path, '/');
    return $path === '' ? '/' : $path;
}

$routes = [
    // [method, pattern, handler] — {id} captures one segment.
    ['GET',    '/health', 'h_health'],
    ['GET',    '/config/public', 'h_public_config'],
    ['GET',    '/events', 'h_events'],
    ['GET',    '/events/poll', 'h_events_poll'],
    ['POST',   '/auth/register', 'h_register'],
    ['POST',   '/auth/login', 'h_login'],
    ['POST',   '/auth/google', 'h_google'],
    ['POST',   '/auth/admin-google', 'h_admin_google'],
    ['POST',   '/auth/session', 'h_session_sync'],
    ['POST',   '/auth/refresh', 'h_refresh'],
    ['POST',   '/auth/logout', 'h_logout'],
    ['POST',   '/auth/logout-all', 'h_logout_all'],
    ['POST',   '/auth/forgot-password', 'h_forgot_password'],
    ['POST',   '/auth/reset-password', 'h_reset_password'],
    ['GET',    '/auth/me', 'h_me'],
    ['PATCH',  '/auth/me', 'h_update_me'],
    ['POST',   '/auth/change-password', 'h_change_password'],
    ['GET',    '/catalogue/products', 'h_products'],
    ['GET',    '/networks', 'h_networks'],
    ['GET',    '/announcements', 'h_announcements'],
    ['GET',    '/public/announcements', 'h_public_announcements'],
    ['GET',    '/dashboard', 'h_dashboard'],
    ['GET',    '/simulations', 'h_simulations'],
    ['POST',   '/simulations', 'h_run_simulation'],
    ['GET',    '/testnet/records', 'h_testnet_records'],
    ['GET',    '/wallet', 'h_wallet'],
    ['GET',    '/wallet/ledger', 'h_ledger'],
    ['GET',    '/wallet/credit-requests', 'h_credit_requests'],
    ['POST',   '/transfers/lookup', 'h_transfer_lookup'],
    ['POST',   '/transfers/send', 'h_transfer_send'],
    ['GET',    '/transfers', 'h_transfers'],
    ['POST',   '/wallet/credit-requests', 'h_create_credit_request'],
    ['GET',    '/notifications', 'h_notifications'],
    ['POST',   '/notifications/read-all', 'h_notifications_read_all'],
    ['POST',   '/notifications/{id}/read', 'h_notification_read'],
    ['GET',    '/subscription/plans', 'h_subscription_plans'],
    ['GET',    '/subscription', 'h_subscription'],
    ['POST',   '/subscription/purchase', 'h_subscription_purchase'],
    ['GET',    '/messages', 'h_messages'],
    ['POST',   '/messages', 'h_create_message'],
    ['POST',   '/messages/read', 'h_messages_read'],
    ['GET',    '/payments/plans', 'h_plans'],
    ['GET',    '/payments/invoices', 'h_invoices'],
    ['POST',   '/payments/invoices', 'h_create_invoice'],
    ['POST',   '/payments/webhook/{id}', 'h_payment_webhook'],
    // Admin
    ['GET',    '/admin/stats', 'h_admin_stats'],
    ['GET',    '/admin/products', 'h_admin_products'],
    ['POST',   '/admin/products', 'h_admin_create_product'],
    ['POST',   '/admin/products/reorder', 'h_admin_reorder_products'],
    ['PATCH',  '/admin/products/{id}', 'h_admin_update_product'],
    ['DELETE', '/admin/products/{id}', 'h_admin_delete_product'],
    ['GET',    '/admin/users', 'h_admin_users'],
    ['POST',   '/admin/users/notify', 'h_admin_notify_users'],
    ['GET',    '/admin/users/{id}', 'h_admin_user_detail'],
    ['PATCH',  '/admin/users/{id}', 'h_admin_update_user'],
    ['DELETE', '/admin/users/{id}', 'h_admin_delete_user'],
    ['POST',   '/admin/users/{id}/reset-password', 'h_admin_reset_user_password'],
    ['GET',    '/admin/users/{id}/simulations', 'h_admin_user_simulations'],
    ['POST',   '/admin/orders/{id}/review', 'h_admin_review_order'],
    ['POST',   '/admin/credits/adjust', 'h_admin_adjust_credits'],
    ['GET',    '/admin/credit-requests', 'h_admin_credit_requests'],
    ['POST',   '/admin/credit-requests/{id}/review', 'h_admin_review_credit_request'],
    ['GET',    '/admin/credit-requests/{id}/screenshot', 'h_admin_credit_request_screenshot'],
    ['GET',    '/admin/payments', 'h_admin_payments'],
    ['POST',   '/admin/payments/{id}/review', 'h_admin_review_payment'],
    ['GET',    '/admin/settings', 'h_admin_settings'],
    ['PATCH',  '/admin/settings', 'h_admin_update_settings'],
    ['GET',    '/admin/announcements', 'h_admin_announcements'],
    ['POST',   '/admin/announcements', 'h_admin_create_announcement'],
    ['PATCH',  '/admin/announcements/{id}', 'h_admin_update_announcement'],
    ['DELETE', '/admin/announcements/{id}', 'h_admin_delete_announcement'],
    ['GET',    '/admin/networks', 'h_admin_networks'],
    ['PATCH',  '/admin/networks/{id}', 'h_admin_update_network'],
    ['GET',    '/admin/plans', 'h_admin_plans'],
    ['PATCH',  '/admin/plans/{id}', 'h_admin_update_plan'],
    ['GET',    '/admin/subscription-plans', 'h_admin_subscription_plans'],
    ['POST',   '/admin/subscription-plans', 'h_admin_create_subscription_plan'],
    ['PATCH',  '/admin/subscription-plans/{id}', 'h_admin_update_subscription_plan'],
    ['DELETE', '/admin/subscription-plans/{id}', 'h_admin_delete_subscription_plan'],
    ['GET',    '/admin/subscriptions', 'h_admin_subscriptions'],
    ['POST',   '/admin/subscriptions', 'h_admin_assign_subscription'],
    ['POST',   '/admin/subscriptions/{id}/extend', 'h_admin_extend_subscription'],
    ['POST',   '/admin/subscriptions/{id}/cancel', 'h_admin_cancel_subscription'],
    ['GET',    '/admin/messages', 'h_admin_messages'],
    ['GET',    '/admin/messages/{id}', 'h_admin_message_thread'],
    ['POST',   '/admin/messages/{id}', 'h_admin_reply_message'],
    ['POST',   '/admin/messages/{id}/read', 'h_admin_messages_read'],
    ['GET',    '/admin/audit-logs', 'h_admin_audit_logs'],
];

$method = strtoupper($_SERVER['REQUEST_METHOD'] ?? 'GET');
$path = tl_route_path();
$pathMatched = false;
try {
    foreach ($routes as [$routeMethod, $pattern, $handler]) {
        $regex = '#^' . str_replace('\{id\}', '([^/]+)', preg_quote($pattern, '#')) . '$#';
        if (!preg_match($regex, $path, $m)) continue;
        $pathMatched = true;
        if ($routeMethod !== $method) continue;
        $handler(...array_slice($m, 1));
        exit;
    }
    if ($pathMatched) {
        throw new ApiError(405, 'method_not_allowed', 'method not allowed for this route');
    }
    throw errNotFound('route');
} catch (ApiError $e) {
    tl_error_json($e);
} catch (Throwable $e) {
    error_log('tetherlab php-api: ' . $e->getMessage());
    tl_error_json(new ApiError(500, 'internal_error', 'internal server error'));
}
