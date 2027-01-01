// The sizes of SVG images with and without a ratio.
(()=>[...document.images].map(i=>{const r=i.getBoundingClientRect();return i.dataset.n.slice(4)+' = '+r.width+'x'+r.height+' | '+i.naturalWidth+'x'+i.naturalHeight}).join('\n'))()
