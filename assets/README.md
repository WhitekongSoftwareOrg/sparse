# Escenas de Sparse

Los archivos comprimidos se han generado a partir de las 34 escenas de [bas3line/ascii](https://github.com/bas3line/ascii/tree/5f46144f3071fa83353db60fa50902520ae1eabc/src/pieces), de Shubham (@bas3line), bajo [licencia MIT](LICENSE).

Cada escena contiene una paleta de 256 entradas RGB y 160 fotogramas de 200 × 100 a 10 fotogramas por segundo. Cada celda ocupa un byte. Los seis bits superiores seleccionan el color y los dos inferiores indican espacio, `·`, `•` o `●`. De cada grupo de cuatro entradas de la paleta, la primera contiene el fondo y la última conserva el color original. Los fotogramas se guardan como diferencias XOR y se comprimen con gzip.

En modo de texto, Rust reproduce los puntos y sus colores directamente a 200 × 100. Para otras dimensiones, calcula el tamaño del punto según la superficie cubierta y mezcla los colores de los puntos visibles. Una trama fija reparte los tamaños intermedios entre celdas vecinas. El último segundo se funde con el primero para cerrar el bucle.

En modo Sixel, Rust interpola el tamaño de los puntos vecinos y toma el color del que más contribuye. Dibuja círculos con bordes suavizados en una cuadrícula independiente de la fuente. El buscador y la barra usan la misma cuadrícula y el mismo dibujo de círculos. Sparse reserva las celdas de texto para la terminal, reutiliza los controles mientras su estado no cambie y solo envía los fragmentos de fondo que cambian entre fotogramas. Ambos modos usan los mismos recursos y tiempos de animación.

Solo para regenerar los recursos se necesita Node.js 22.18 o posterior. Desde la raíz del proyecto, con una copia del repositorio original en la revisión indicada, ejecuta lo siguiente.

```sh
node tools/import-scenes.mjs /ruta/al/repositorio/ascii
cargo test --release --locked
./install.sh
```

La compilación habitual y el ejecutable funcionan sin Node.js.
