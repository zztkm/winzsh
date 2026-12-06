const page = location.pathname.split('/').pop() || 'index.html';
for (const link of document.querySelectorAll('.chapters a')) {
  if (link.getAttribute('href') === page) link.setAttribute('aria-current', 'page');
}
