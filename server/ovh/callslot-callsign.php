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

$request = curl_init('https://orarioo.it/api/callslot-callsign.php?id=' . $id);
curl_setopt_array($request, [
    CURLOPT_RETURNTRANSFER => true,
    CURLOPT_CONNECTTIMEOUT_MS => 1500,
    CURLOPT_TIMEOUT_MS => 5500,
    CURLOPT_MAXFILESIZE => 4096,
]);
$body = curl_exec($request);
$status = curl_getinfo($request, CURLINFO_RESPONSE_CODE);
curl_close($request);
$data = is_string($body) ? json_decode($body, true) : null;
if ($status !== 200 || !is_string($data['callsign'] ?? null)) {
    http_response_code(503);
    exit('{}');
}

$callsign = $data['callsign'];
header('Cache-Control: private, max-age=' . ($callsign === '' ? 900 : 86400));
echo json_encode(['callsign' => $callsign]);
