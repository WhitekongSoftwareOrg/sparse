# Sparse

Primera pantalla de un navegador de terminal para Linux, escrita en Rust con Ratatui y Crossterm.

![Sparse con el buscador y las barras compactas](captura.png)

## Abrir

Ejecuta `sparse`, `sparse.cli` o selecciona **Sparse** en el lanzador de aplicaciones. También puedes abrir el ejecutable `./sparse` desde la carpeta del proyecto.

Con escritorio gráfico, Sparse abre otra terminal a pantalla completa. Prueba Foot en Wayland y después Kitty, Alacritty o xterm, según estén instalados. Solo se ha verificado la ventana gráfica con Foot en Hyprland. Sin un emulador compatible, usa la terminal actual. Para elegir esta última opción explícitamente, ejecuta `sparse --here`.

## Fondo e interfaz

Sparse detecta si la terminal admite imágenes Sixel y comunica el tamaño de sus celdas en píxeles. Si dispone de ambos datos, dibuja la escena, el contorno del buscador, la lupa y los botones con la misma trama de puntos. El texto editable y el cursor usan la fuente nativa. Las barras ocupan una fila cada una y usan una tipografía más pequeña en el modo gráfico. El color de los controles se elige de la paleta de cada escena y se mantiene estable durante la animación. En la ventana de Foot que abre Sparse, la interfaz usa una fuente de 17 puntos. Con `--here` se conserva la fuente de la terminal actual.

Si la detección falla, Sparse usa automáticamente los caracteres `·`, `•` y `●`. En este modo la interfaz y el fondo comparten el tamaño de letra y la lupa se simplifica a un punto. Ningún modo modifica la configuración de tu terminal.

| Comando | Resultado |
| --- | --- |
| `sparse` | Detección automática y densidad 2 |
| `sparse --density 1` | Puntos grandes, hasta 200 × 100 |
| `sparse --density 2` | Puntos medianos, hasta 400 × 200 |
| `sparse --density 3` | Puntos finos, hasta 600 × 300 |
| `sparse --text` | Modo de texto original, con interlineado compacto en Foot |
| `sparse --sixel` | Omite la detección del protocolo. Requiere una terminal compatible que comunique sus dimensiones en píxeles |

Puedes combinar estas opciones con `--here`. La densidad ajusta la trama del fondo y de los controles gráficos sin cambiar el tamaño del texto. Sparse la limita según el espacio disponible. Las densidades 2 y 3 interpolan las 200 × 100 muestras originales para conseguir una trama más fina. En conexiones lentas conviene usar `--text` para reducir el tráfico.

## Controles

Sparse abre una pestaña en cada sesión. Cada pestaña conserva su texto mientras esté abierta. La fila de marcadores está preparada para una próxima fase.

| Atajo o botón | Acción |
| --- | --- |
| Ctrl+N o `+` | Abrir una pestaña |
| Ctrl+Q o `×` | Cerrar la pestaña. Al cerrar la última, Sparse sale |
| Ctrl+1–9 o Alt+1–9 | Seleccionar una de las primeras nueve pestañas |
| Ctrl+Tab o F6 | Ir a la siguiente pestaña |
| Ctrl+Mayús+Tab o F5 | Ir a la pestaña anterior |

También puedes seleccionar una pestaña con el ratón. Si no caben todas, usa las flechas de la barra superior. Los atajos con Alt y F5/F6 sirven cuando la terminal reserva las combinaciones con Ctrl.

La caja de direcciones empieza enfocada. Pega una URL HTTP o HTTPS y pulsa Intro. Una dirección como `example.org/docs` se abre por HTTPS. En una página, Ctrl+L vuelve a enfocar la dirección y Ctrl+U borra el texto hasta el cursor.

| Tecla o botón | Acción |
| --- | --- |
| F1 | Abrir el panel de atajos. Para cerrarlo, pulsa F1, Esc o su `×` |
| F2 | Avanza a la siguiente escena en orden alfabético. Tras la última vuelve a la primera. |
| F3 | Cambiar buscador, pendiente de implementar. |
| F4 | Configuración, pendiente de implementar. |
| Esc o Ctrl+C | Salir. |

Los cuatro botones de la barra admiten clics. El fondo animado también está disponible sin conexión.

## Navegar por la web

Al abrir la primera URL, Sparse busca Chromium o Google Chrome en el sistema y arranca una instancia sin ventana. El perfil se guarda en `~/.sparse/perfil-web`, de forma separada del navegador habitual. Las pestañas comparten esa instancia y tienen sus propias páginas e historial.

Chromium ejecuta el HTML, CSS y JavaScript. Sparse dibuja la vista de la página en tonos de la paleta de la escena, con una trama fina en el modo gráfico. Los clics, la rueda y el teclado llegan a la página real. La barra de direcciones y los controles de Sparse siguen usando texto nativo. El modo `--text` representa la página con caracteres de puntos y tiene menos detalle visual.

Puedes consultar el ejecutable detectado con `sparse --browser-path`. Si falta el motor, `sparse --install-browser` ofrece instalar el paquete de Chromium mediante el gestor del sistema en Arch y Omarchy. En otras distribuciones instala Chromium con su gestor de paquetes. `SPARSE_BROWSER` permite indicar un ejecutable concreto y `SPARSE_BROWSER_PROFILE` permite escoger el directorio del perfil.

| Atajo o gesto | Acción |
| --- | --- |
| Intro en la barra de direcciones | Abrir la URL escrita |
| Tab y Mayús+Tab | Recorrer controles de la página |
| Clic o Intro | Interactuar con enlaces, botones y formularios |
| Alt+← y Alt+→ o los botones ‹ y › | Atrás y adelante |
| Flechas, RePág, AvPág o rueda | Desplazar el documento |

`sparse --reader` activa la vista de lectura anterior con texto nativo, encabezados, listas, código y enlaces. Esta opción abre HTML estático directamente y mantiene hasta 32 entradas de historial por pestaña.

## Configuración

Sparse guarda la última escena en `~/.sparse/config.toml` al cambiar de fondo, tanto con F2 como con el ratón. Al volver a abrirlo recupera esa escena. En el primer inicio o si la escena guardada ya no existe, elige una al azar y guarda su nombre. El texto del buscador se queda en memoria.

Puedes editar el archivo con Sparse cerrado. Por ejemplo, para iniciar con Aurora Fjord, usa esta entrada.

```toml
background = "aurora-fjord"
```

El guardado conserva las demás opciones y comentarios del archivo. Si el TOML contiene errores de sintaxis, Sparse deja el archivo intacto.

## Compilar e instalar

Se necesita Rust estable con Cargo. Desde este directorio ejecuta lo siguiente.

```sh
cargo test --release --locked
./install.sh
```

El instalador compila el binario, lo copia a la raíz del proyecto, enlaza ambos comandos en `~/.local/bin` y registra el lanzador del usuario. Vuelve a ejecutarlo si mueves el proyecto o cambias el código. Para probar modificaciones sin instalar, usa `cargo run --release -- --here`.

Si el gestor de versiones no encuentra Cargo, puedes usar `~/.cargo/bin/cargo` con rustup.

## Arte

Sparse incluye 34 escenas de [bas3line/ascii](https://github.com/bas3line/ascii), incluida [Aurora Fjord](https://ascii.rest/aurora-fjord/). El nombre de la escena y el crédito se muestran en la esquina inferior derecha del fondo, encima del menú. Al pasar el ratón sobre GitHub, la dirección se subraya y la terminal muestra una mano si admite OSC 22. El clic conserva el foco y no abre ninguna página.

![Puntero sobre el crédito de GitHub](credito.png)

En modo gráfico, Sparse dibuja el crédito en pequeño con Liberation Mono, incluida bajo la [licencia SIL Open Font License](assets/fonts/LICENSE). En modo de texto usa el tamaño de letra de la terminal. Ejecuta `sparse --credits` para consultar la licencia MIT.

El binario contiene las escenas en color. Cada animación dura 15 segundos y se repite con un fundido. [Detalles de la importación](assets/README.md).
