<?php
declare(strict_types=1);

header('Content-Type: application/json; charset=utf-8');
header('X-Content-Type-Options: nosniff');
header('Cache-Control: no-store');

if (($_SERVER['REQUEST_METHOD'] ?? '') !== 'GET') {
    header('Allow: GET');
    http_response_code(405);
    exit('{}');
}

$id = $_GET['id'] ?? null;
if (!is_string($id) || !preg_match('/\A[1-9][0-9]{6}\z/', $id)) {
    http_response_code(400);
    exit('{}');
}

$request = curl_init('https://database.radioid.net/api/dmr/user/?id=' . $id);
curl_setopt_array($request, [
    CURLOPT_RETURNTRANSFER => true,
    CURLOPT_CONNECTTIMEOUT_MS => 1500,
    CURLOPT_TIMEOUT_MS => 4000,
    CURLOPT_MAXFILESIZE => 65536,
    CURLOPT_HTTPHEADER => ['Accept: application/json'],
    CURLOPT_USERAGENT => 'CallSlot (+https://orarioo.it/iu3nnx/)',
]);
$body = curl_exec($request);
$status = curl_getinfo($request, CURLINFO_RESPONSE_CODE);
curl_close($request);
$data = is_string($body) ? json_decode($body, true, 16) : null;
if ($status !== 200 || !is_array($data['results'] ?? null)) {
    http_response_code(503);
    exit('{}');
}

$callsign = '';
foreach ($data['results'] as $row) {
    $candidate = strtoupper(trim((string) ($row['callsign'] ?? '')));
    if ((string) ($row['id'] ?? $row['radio_id'] ?? '') === $id
        && preg_match('~\A(?=[A-Z0-9/-]*[A-Z])[A-Z0-9/-]{3,10}\z~', $candidate)) {
        $callsign = $candidate;
        break;
    }
}
header('Cache-Control: private, max-age=' . ($callsign === '' ? 900 : 86400));
echo json_encode(['callsign' => $callsign], JSON_THROW_ON_ERROR);
