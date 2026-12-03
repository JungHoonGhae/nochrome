import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const OUT_FILE = path.join(__dirname, "03-ledger-table-20p.html");
const ROW_COUNT = 685;

const rows = [];
let grandTotal = 0;
for (let i = 1; i <= ROW_COUNT; i++) {
  const code = `TX-${String(i).padStart(4, "0")}`;
  const vendor = i % 3 === 0 ? `클라우드 인프라 (${i})` : i % 2 === 0 ? `글로벌 정산 (${i})` : `물류 파트너 (${i})`;
  const qty = (i % 9) + 1;
  const unit = 12500 * ((i % 7) + 1);
  const amount = qty * unit;
  grandTotal += amount;
  rows.push(
    `      <tr><td class="mono">${code}</td><td>${vendor}</td><td class="mono">2026-12-${String((i % 28) + 1).padStart(2, "0")}</td><td class="num mono">${qty}</td><td class="num mono">₩${amount.toLocaleString("en-US")}</td></tr>`
  );
}

const html = `<!DOCTYPE html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>2026 Financial Audit Ledger (20-Page Benchmark)</title>
<style>
  @font-face {
    font-family: "Pretendard";
    font-weight: 400;
    font-style: normal;
    src: url("fonts/Pretendard-Regular.ttf") format("truetype");
  }
  @font-face {
    font-family: "Pretendard";
    font-weight: 700;
    font-style: normal;
    src: url("fonts/Pretendard-Bold.ttf") format("truetype");
  }
  @font-face {
    font-family: "JetBrains Mono";
    font-weight: 400;
    font-style: normal;
    src: url("fonts/JetBrainsMono-Regular.ttf") format("truetype");
  }
  @page {
    size: A4;
    margin: 14mm 12mm;
  }
  * {
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }
  body {
    font-family: "Pretendard", sans-serif;
    font-size: 8.5pt;
    line-height: 1.35;
    color: #0f172a;
    background: #ffffff;
  }
  h1 {
    font-size: 13pt;
    font-weight: 700;
    margin-bottom: 8px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  thead {
    display: table-header-group;
  }
  tfoot {
    display: table-footer-group;
  }
  tr {
    break-inside: avoid;
    page-break-inside: avoid;
  }
  th, td {
    border-bottom: 1px solid #cbd5e1;
    padding: 5px 7px;
    text-align: left;
  }
  thead th {
    background: #0f172a;
    color: #ffffff;
    font-weight: 700;
    font-size: 8pt;
  }
  tbody tr:nth-child(even) {
    background: #f8fafc;
  }
  tfoot td {
    background: #e2e8f0;
    font-weight: 700;
    border-top: 2px solid #0f172a;
  }
  .num {
    text-align: right;
  }
  .mono {
    font-family: "JetBrains Mono", monospace;
    font-size: 8pt;
  }
</style>
</head>
<body>
  <h1>2026년 4분기 감사 원장 (총 ${ROW_COUNT}건)</h1>
  <table>
    <thead>
      <tr>
        <th>항목 코드</th>
        <th>거래처</th>
        <th>일자</th>
        <th class="num">수량</th>
        <th class="num">금액</th>
      </tr>
    </thead>
    <tbody>
${rows.join("\n")}
    </tbody>
    <tfoot>
      <tr>
        <td colspan="4">총 합계 (${ROW_COUNT}건)</td>
        <td class="num mono">₩${grandTotal.toLocaleString("en-US")}</td>
      </tr>
    </tfoot>
  </table>
</body>
</html>
`;

fs.writeFileSync(OUT_FILE, html, "utf8");
console.log(`Generated ${OUT_FILE} (${ROW_COUNT} rows, ${Buffer.byteLength(html)} bytes)`);
