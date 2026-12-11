const { chromium } = require('playwright');
(async () => {
  const b = await chromium.launch(); const p = await b.newPage();
  let html = '<style>body{font:14px serif} h1{page-break-before:always}</style>';
  for (let i = 1; i <= 6; i++) { html += `<h1>Kapitel ${i}</h1>`; for (let j = 0; j < 14; j++) html += `<p>Absatz ${j}: ` + 'Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor. '.repeat(4) + '</p>'; }
  await p.setContent(html); await p.pdf({ path: process.argv[2], format: 'A4' }); await b.close();
})();
