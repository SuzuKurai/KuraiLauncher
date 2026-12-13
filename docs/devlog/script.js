document.addEventListener('DOMContentLoaded', () => {
    const filterButtons = document.querySelectorAll('.filter-btn');
    const changeItems = document.querySelectorAll('.change-item');
    const versionBlocks = document.querySelectorAll('.version-block');
    const downloadButtons = document.querySelectorAll('.btn-download-action');

    // 1. FILTRADO DE CATEGORÍAS (Novedades, Cambios y Bugs)
    filterButtons.forEach(button => {
        button.addEventListener('click', () => {
            filterButtons.forEach(btn => btn.classList.remove('active'));
            button.classList.add('active');

            const filterValue = button.getAttribute('data-filter');

            if (filterValue === 'all') {
                changeItems.forEach(item => item.style.display = 'flex');
                versionBlocks.forEach(block => block.style.display = 'flex');
                return;
            }

            versionBlocks.forEach(block => {
                let hasVisibleChanges = false;
                const itemsInBlock = block.querySelectorAll('.change-item');

                itemsInBlock.forEach(item => {
                    if (item.classList.contains(`type-${filterValue}`)) {
                        item.style.display = 'flex';
                        hasVisibleChanges = true;
                    } else {
                        item.style.display = 'none';
                    }
                });

                block.style.display = hasVisibleChanges ? 'flex' : 'none';
            });
        });
    });

    // 2. DETECTOR DE RELEASES REALES EN GITHUB
    async function verificarReleasesEnGithub() {
        for (const btn of downloadButtons) {
            const textSpan = btn.querySelector('span');
            const icon = btn.querySelector('i');
            const targetUrl = btn.getAttribute('data-target-url');

            if (!targetUrl || targetUrl === "#") {
                configurarBotonEnEspera(btn, textSpan, icon);
                continue;
            }

            // Extraer el tag del enlace (Ej: "v1.0.2")
            const parts = targetUrl.split('/tag/');
            const tag = parts.length > 1 ? parts[1] : '';

            try {
                // Consultamos la API: la release existe si responde OK.
                const apiResponse = await fetch(`https://api.github.com/repos/SuzuKurai/KuraiLauncher/releases/tags/${tag}`);
                if (!apiResponse.ok) {
                    configurarBotonEnEspera(btn, textSpan, icon);
                    continue;
                }
                const release = await apiResponse.json();
                // Enlazar directamente al instalador si la release trae assets
                // (Tauri/NSIS: KuraiLauncher_<ver>_x64-setup.exe; antes: KuraiLauncher_Setup.exe)
                const setupAsset = (release.assets || []).find(a =>
                    a.name.toLowerCase().includes('setup') || a.name.toLowerCase().endsWith('.exe'));
                const url = setupAsset ? setupAsset.browser_download_url : targetUrl;
                configurarBotonDisponible(btn, textSpan, icon, url);
            } catch (error) {
                // Sin red / fallo de la API: permitir el clic a la página de la release
                configurarBotonDisponible(btn, textSpan, icon, targetUrl);
            }
        }
    }

    function configurarBotonDisponible(btn, textSpan, icon, url) {
        btn.className = "btn-download-action available"; 
        textSpan.innerText = "Descargar";
        icon.className = "fa-solid fa-download";
        
        btn.onclick = (e) => {
            e.preventDefault();
            window.open(url, '_blank');
        };
    }

    function configurarBotonEnEspera(btn, textSpan, icon) {
        btn.className = "btn-download-action waiting-release"; 
        textSpan.innerText = "...";
        icon.className = "fa-solid fa-clock";
        
        btn.onclick = (e) => {
            e.preventDefault();
        };
    }

    verificarReleasesEnGithub();
});