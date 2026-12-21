<?php
// Copy to config.php ONLY if not using install.php (which generates this
// with random secrets). Never commit config.php.
if (!defined('TL_CONFIG_ACCESS')) { http_response_code(403); exit; }
return [
    'driver' => 'mysql',                 // mysql (production) | sqlite (tests)
    'host' => 'sqlXXX.infinityfree.com', // from InfinityFree control panel
    'port' => 3306,
    'dbname' => 'if0_XXXXXXXX_tetherlab',
    'username' => 'if0_XXXXXXXX',
    'password' => 'CHANGE_ME',
    // 'sqlite_path' => __DIR__ . '/tetherlab.sqlite',
    'jwt_secret' => 'CHANGE_ME_AT_LEAST_32_RANDOM_CHARACTERS',
    'webhook_secret' => '',              // '' = payment webhook fails closed
    'cookie_path' => '/api',
    'cookie_secure' => null,             // null = Secure when HTTPS
    'cors_origins' => [],                // extra allowed origins; same host always allowed
    'trusted_proxy' => false,
    'payment_provider' => 'local_test_double',
    // 'upload_dir' => '/home/ACCOUNT/tetherlab_private_uploads', // optional:
    // payment screenshots; default is outside htdocs when detectable,
    // else api/private_uploads (deny-all .htaccess, admin-only serving)
    'base_path' => '',                   // set only if API is not mounted at /api
];
