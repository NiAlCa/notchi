<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>Un notch vivo para Windows.</b><br>
Su música, sus tiempos, sus tareas, sus archivos y sus baterías, a un vistazo en lo alto de la pantalla.</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=versi%C3%B3n&color=ff8a3d" alt="Última versión"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml/badge.svg?branch=main" alt="Estado del CI"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 y 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 y arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/licencia-MIT-lightgrey" alt="Licencia MIT"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>Español</b></p>

<p align="center"><img src=".github/readme/notchi-es.webp" width="100%" alt="Una pantalla con el notch en lo alto: pasa por la música, la letra, el Pomodoro, el agua, el estante y las tareas, se cierra y avisa de que se conectaron los auriculares"></p>

<p align="center"><a href="#instalar">Instalar</a> · <a href="#páginas">Páginas</a> · <a href="#a-su-gusto">A su gusto</a> · <a href="#su-privacidad">Privacidad</a> · <a href="#preguntas">Preguntas</a></p>

<table>
<tr>
<td width="25%" valign="top"><b>Ligero</b><br>Unos 4 MB, escrito en Rust. Cerrado y quieto, 0 % de CPU.</td>
<td width="25%" valign="top"><b>Privado</b><br>Nada sale de su PC salvo la búsqueda de letras, y solo si las usa.</td>
<td width="25%" valign="top"><b>No estorba</b><br>Nunca coge el teclado por su cuenta, y se esconde a pantalla completa.</td>
<td width="25%" valign="top"><b>En su idioma</b><br>69 idiomas, también los de derecha a izquierda.</td>
</tr>
</table>

<details>
<summary><b>Más sobre estas cuatro cosas</b></summary>

- **Ligero.** Un solo programa de unos 4 MB, escrito en Rust y sin motor web dentro. Cerrado y sin nada moviéndose gasta 0 % de CPU y, con el estilo Clásico, de 10 a 16 MB de memoria.
- **Privado.** Nada sale de su PC salvo la búsqueda de letras, y solo con el modo Letras puesto.
- **No estorba.** Nunca coge el teclado por su cuenta, y se esconde con juegos, vídeos y presentaciones a pantalla completa.
- **En su idioma.** 69 idiomas, también los de derecha a izquierda, con la fecha y la hora como en su región de Windows.

</details>

## Instalar

1. Abra [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **Complementos** → **Notchi** → **Instalar**.
2. Pulse **Abrir**.
3. Siga la configuración inicial, que es corta, o ciérrela en cualquier paso: se repite desde Configuración → General. Notchi solo arranca con Windows si usted dice que sí.

<details>
<summary><b>Las actualizaciones, y cómo abrir Configuración</b></summary>

Rusty Files lo mantiene al día; Notchi nunca se actualiza solo. Tras actualizar, una ventana enseña las novedades, una vez. Para abrir Configuración, pulse el engranaje que sale junto a los iconos de página, abajo en el notch abierto, o haga clic derecho en su icono de la bandeja.

</details>

<details>
<summary><b>Sin Rusty Files</b></summary>

Descargue el zip de su PC de la [última versión](https://github.com/NiAlCa/notchi/releases/latest) (`x64` para la mayoría, `arm64` para ARM), descomprímalo donde lo vaya a dejar y abra `notchi.exe`.

- No está firmado, así que Windows puede avisar antes de abrirlo. La versión trae un `SHA256SUMS.txt` para comprobar la descarga.
- Abierto así, activa **Iniciar con Windows** la primera vez. Se quita en Configuración → General.
- Las versiones nuevas corren de su cuenta: descargue el zip nuevo y cambie el archivo.

</details>

## Señálelo y se abre

Cerrado es un reloj pequeño con la batería. Al llevar el puntero encima se abre, y la rueda cambia de página. Cuando pasa algo, como enchufar el cargador, lo cuenta un momento y vuelve a ser un reloj.

<p align="center"><img src=".github/readme/icons-es.webp" width="700" alt="El puntero pasa por los puntos de abajo del notch y se convierten en iconos, uno por página, con un engranaje al final"></p>

Los puntos de abajo del notch abierto son las páginas. Lleve el puntero encima y se convierten en iconos, uno por página, con un engranaje al final: pulse un icono para ir a esa página, o el engranaje para abrir Configuración.

## Páginas

<table>
<tr>
<td width="50%" valign="top"><img src=".github/readme/music-es.webp" width="100%" alt="Página Música: carátula, título, barra de progreso y botones"><br><b>Música</b><br>Carátula, controles y volumen. Pulse la canción para ir a su aplicación o a su pestaña.</td>
<td width="50%" valign="top"><img src=".github/readme/lyrics-es.webp" width="100%" alt="La letra junto al reproductor, con la línea actual resaltada"><br><b>Letras</b><br>La letra al ritmo de la canción. Un clic en una línea salta allí.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/video-es.webp" width="100%" alt="Página de vídeo: miniatura ancha y botones de 10 segundos"><br><b>Vídeo</b><br>La miniatura entera, y 10 segundos atrás o adelante.</td>
<td width="50%" valign="top"><img src=".github/readme/pomodoro-es.webp" width="100%" alt="Página Pomodoro: anillo, tiempo que queda y los iconos de la cuenta atrás y el cronómetro"><br><b>Pomodoro</b><br>Concentración y descansos, cuenta atrás y cronómetro.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/shelf-es.webp" width="100%" alt="Página Estante con una imagen, dos documentos y una carpeta"><br><b>Estante</b><br>Suelte archivos en el notch, y sáquelos a donde quiera.</td>
<td width="50%" valign="top"><img src=".github/readme/clipboard-es.webp" width="100%" alt="Página Portapapeles con los últimos textos copiados, uno de ellos fijado"><br><b>Portapapeles</b><br>Los últimos textos que copió, a un clic.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/water-es.webp" width="100%" alt="Página Agua: litros de hoy, botón Beber y gráfico por horas"><br><b>Agua y contadores</b><br>El total de hoy frente a su objetivo, y contadores propios.</td>
<td width="50%" valign="top"><img src=".github/readme/devices-es.webp" width="100%" alt="Página Dispositivos con la batería de un mando, un ratón, unos auriculares y un teclado"><br><b>Dispositivos</b><br>La batería de sus aparatos inalámbricos. Apagada hasta que la encienda.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/desktops-es.webp" width="100%" alt="Página Escritorios con tres escritorios virtuales y las ventanas de cada uno"><br><b>Escritorios</b><br>Sus escritorios virtuales y sus ventanas. Apagada hasta que la encienda.</td>
<td width="50%" valign="top"><img src=".github/readme/resources-es.webp" width="100%" alt="Página Recursos del sistema: el procesador con su último minuto en una gráfica, y barras de memoria, gráfica y red"><br><b>Recursos del sistema</b><br>Procesador, memoria, gráfica, red y más. Apagada hasta que la encienda.</td>
</tr>
</table>

<details>
<summary><b>Cada página, en detalle</b></summary>

- **Música.** Carátula, barra de progreso que se puede pulsar, controles y volumen. Con Spotify, YouTube en el navegador y cualquier reproductor que salga en los controles multimedia de Windows. **Pulse la carátula o el título para ir a su aplicación**, y a su pestaña si suena en el navegador. Con varias aplicaciones sonando, gana la que marque como preferida; si no hay, la que lleva una canción, no un aviso ni un sonido corto. Y puede hacer que una no salga nunca.
- **Letras.** La letra al ritmo de la canción. Un clic en una línea salta allí.
- **Vídeo.** La miniatura entera, 10 segundos atrás y adelante, y un botón que lleva a su ventana y a su pestaña.
- **Pomodoro.** Concentración y descansos, o su propio ciclo fase a fase, cada una con su tiempo, color y sonido. También cuenta atrás y cronómetro. Siguen donde iban tras reiniciar.
- **Estante.** Suelte archivos y carpetas en el notch, y sáquelos arrastrando a donde quiera. Quitar uno nunca borra el archivo.
- **Portapapeles.** Los últimos textos que copió. Un clic lo vuelve a copiar; fije los que repite. Lo que un gestor de contraseñas marca como privado nunca se guarda.
- **Agua y contadores.** El total de hoy frente a su objetivo, un gráfico por horas y recordatorios si los quiere. Añada hasta 12 contadores propios: cafés, descansos, pasos…
- **Dispositivos.** La batería de auriculares y ratones Bluetooth, mandos de Xbox y algunos ratones y teclados inalámbricos. Apagada hasta que la encienda.
- **Escritorios.** Los escritorios virtuales de Windows y las ventanas de cada uno. Pulse un escritorio para ir a él, o una ventana para ponerla delante. Apagada hasta que la encienda.
- **Recursos del sistema.** Procesador, memoria, gráfica, red, disco, batería y tiempo encendido, en cinco vistas. De serie solo mide mientras se ve. Apagada hasta que la encienda.

</details>

### Tareas, con planificador

<p align="center"><img src=".github/readme/planner-es.webp" width="780" alt="El planificador: el calendario de diciembre a la izquierda; a la derecha, las tareas del día y las que no tienen fecha"></p>

Escriba una tarea y pulse Enter. El planificador enseña el mes: arrastre una tarea a otro día y póngale hora, nota, lista de color, prioridad, etiquetas, varios avisos o una repetición a su medida.

## Avisa y se va

<p align="center"><img src=".github/readme/notices-es.webp" width="100%" alt="Seis avisos que salen y se van: auriculares conectados, cargando, batería baja del ratón, una tarea a su hora, hora de beber agua y el volumen"></p>

Auriculares, cargador, batería baja, una tarea a su hora, el agua, Internet perdido y recuperado; y el volumen, el brillo, Bloq Mayús y el idioma del teclado. Apague los que no quiera, elija su sonido y cuánto duran, o ponga No molestar y un horario silencioso.

## Cerrado, enseña lo que usted quiera

<p align="center"><img src=".github/readme/closed-es.webp" width="100%" alt="El notch cerrado: la hora y la batería, una canción con su carátula, tres piezas a elegir y Bolitas, que parpadea y se duerme"></p>

Cuando deja el PC, **Bolitas** ocupa el sitio del reloj: parpadea, mira alrededor, se duerme y saluda al volver.

<details>
<summary><b>Qué piezas hay, y cómo se escriben</b></summary>

Elija una pieza para la izquierda, el centro y la derecha: hora, fecha, batería, canción, temporizador, agua, tareas, procesador, memoria, red… Mientras suena una canción, su carátula ocupa el sitio de la batería; se puede quitar. Elija también cómo se escriben casi todas: con su nombre, con un icono o solo la cifra.

</details>

## A su gusto

**Cinco estilos**, del negro liso al cristal líquido. Este es el **Líquido**:

<p align="center"><img src=".github/readme/liquid-es.webp" width="100%" alt="El notch con el estilo Líquido se abre sobre un fondo de colores, que se ve a través del cristal"></p>

Y estos, los otros cuatro:

<table>
<tr>
<td width="50%" align="center"><img src=".github/readme/style-classic-es.webp" width="100%" alt="La página Música con el estilo Clásico"><br><b>Clásico</b></td>
<td width="50%" align="center"><img src=".github/readme/style-smoke-es.webp" width="100%" alt="La página Música con el estilo Ahumado"><br><b>Ahumado</b></td>
</tr>
<tr>
<td width="50%" align="center"><img src=".github/readme/style-frost-es.webp" width="100%" alt="La página Música con el estilo Esmerilado"><br><b>Esmerilado</b></td>
<td width="50%" align="center"><img src=".github/readme/style-light-es.webp" width="100%" alt="La página Música con el estilo Claro"><br><b>Claro</b></td>
</tr>
</table>

**O su propia skin.** Fondo, texto, acentos, borde y forma. Tres ejemplos hechos con lo que ofrece el editor:

<table>
<tr>
<td width="33%"><img src=".github/readme/skin-1-es.webp" width="100%" alt="Una skin morada con acento rosa, en la página Pomodoro"></td>
<td width="33%"><img src=".github/readme/skin-2-es.webp" width="100%" alt="Una skin verde con las esquinas más rectas, en la página Agua"></td>
<td width="33%"><img src=".github/readme/skin-3-es.webp" width="100%" alt="Una skin crema con el texto marrón, en la página Música"></td>
</tr>
</table>

Todo se aplica al momento, y Configuración tiene buscador y Deshacer.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-es.webp">
<img src=".github/readme/settings-light-es.webp" width="700" alt="Configuración, Apariencia: el buscador y las secciones a la izquierda, los cinco estilos a la derecha">
</picture>
</p>

<details>
<summary><b>Estilos, skins, cifras, gestos, tamaño y perfiles</b></summary>

- **Cinco estilos**, del negro liso al cristal líquido.
- **Su propia skin.** Fondo, texto, acentos, borde y forma, sobre cualquier estilo. Se guarda, se exporta y se comparte.
- **Las cifras, a su manera.** El volumen con `%` o solo la barra, el tiempo que queda o el total, "hace 5 min" o la hora exacta, avisos más cortos o más completos: 47 cosas del HUD, los avisos y las páginas, cada una elegida entre ejemplos de verdad.
- **Gestos.** Elija qué hacen el clic derecho, el central, el doble clic y la rueda sobre el notch.
- **Tamaño y sitio.** Del 80 % al 160 %, en la pantalla que quiera, con las páginas que use y en su orden. O deje el notch cerrado en una raya.
- **Perfiles hechos**: Notchi, Ligero, Solo reloj, Música y Productividad.

</details>

<details>
<summary><b>Todos los ajustes</b></summary>

| Sección | Qué se cambia |
| --- | --- |
| **General** | Iniciar con Windows · volver a ver la bienvenida |
| **Idioma y región** | 69 idiomas · región, patrones de hora y fecha, calendarios, semana, números y unidades |
| **Notch** | Cuándo se abre y se cierra · en qué página se abre · gestos · ocultarlo a pantalla completa y en las capturas |
| **Notch cerrado** | Piezas de la izquierda, el centro y la derecha · cómo se escriben casi todas, también con iconos · ancho · qué cambia con una canción, un vídeo o el temporizador · minimalista · elevar al pasar · mascota |
| **Pantalla** | En qué pantalla sale, o seguir a la principal · notch en varias pantallas (experimental) · su tamaño |
| **Apariencia** | El estilo y, en los de cristal, su desenfoque, transparencia, borde, color y sombra · editor de skins y Mis skins · con Rusty Files, qué sigue de él |
| **Páginas** | Encender o apagar cada página y cambiar su orden |
| **Música y vídeo** | Letras sincronizadas · desplazar los títulos largos · ir a su aplicación y a su pestaña del navegador al pulsar la canción · un reproductor preferido, y los que nunca salen |
| **Pomodoro** | Preajustes, los suyos, o fase a fase · vueltas · qué empieza solo |
| **Agua y contadores** | Objetivo diario y hasta tres tamaños de trago · contadores propios · recordatorios |
| **Tareas** | Qué enseña la página y en qué orden · lista de las nuevas · avisar antes · cuánto espera Posponer |
| **Estante** | Qué hace un clic · cuánto guarda · vaciarlo |
| **Portapapeles** | Guardar el historial al cerrar · cuánto guarda · borrarlo |
| **Dispositivos** | Leer las baterías inalámbricas · enseñarlas en la barra · aviso de batería baja y su umbral |
| **Escritorios** | Títulos de las ventanas o solo iconos · en qué pantallas sale la página |
| **Recursos del sistema** | Vista · qué recursos salen y en qué orden · cada cuánto se mide · avisos · seguir midiendo con la página cerrada |
| **Avisos y sonidos** | No molestar y horario silencioso · sonido y duración · qué avisos y HUD salen |
| **Accesibilidad** | Reducir el movimiento |
| **Reglas y perfiles** | Sus reglas · perfiles hechos · órdenes para scripts (`notchi.exe --do`) |
| **Privacidad y datos** | Qué se guarda y dónde · exportar e importar los ajustes · restablecer |
| **Avanzado** | Qué está en marcha · ahorro con batería · todos los ajustes en una lista |
| **Qué enseña** (dentro de cada sección) | Cómo se escriben las cifras, las fechas y los avisos |
| **Acerca de** | Versión · novedades, y si salen tras actualizar · licencias |

</details>

## Reglas: cuando pase esto, haga esto

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/rules-dark-es.webp">
<img src=".github/readme/rules-light-es.webp" width="700" alt="Configuración, Reglas y perfiles: las reglas de ejemplo, con la que abre la música al conectar los auriculares encendida">
</picture>
</p>

Conecta los auriculares y se abre la música; desenchufa el cargador y Notchi ahorra batería. Usted elige qué dispara una regla (una hora, el cargador, la música, una tarea…) y qué hace: abrir una página, cambiar de perfil o de estilo, avisar, hacer sonar algo, abrir un archivo o un enlace. Trae seis ejemplos apagados.

## En su idioma

<p align="center"><img src=".github/readme/languages.webp" width="100%" alt="El mismo aviso de beber agua en japonés, árabe, alemán, hindi, chino, francés, coreano, ruso y hebreo"></p>

69 idiomas. Casi todas las traducciones son automáticas y nadie las ha revisado todavía: [avise](https://github.com/NiAlCa/notchi/issues) si alguna suena mal.

## En varias pantallas (experimental)

<p align="center"><img src=".github/readme/displays-es.webp" width="700" alt="Dos pantallas, cada una con su notch: uno abierto en la música y otro cerrado"></p>

Con dos o más pantallas conectadas, Configuración → Pantalla puede poner un notch en cada una, o solo en las que elija. Viene apagado y sigue en pruebas: cada notch de más gasta un poco más, y con cristal, más; en casos raros puede fallar.

## Con el aspecto de Rusty Files

Instalado desde Rusty Files, Notchi puede seguir su tema, sus colores, su material, su acento, su letra y su idioma, y cambia a la vez que él. En una instalación nueva viene así; si ya usaba Notchi, lo ve como antes hasta que elija el estilo **Rusty Files** en Configuración → Apariencia. Hace falta Rusty Files 1.3.4 o posterior.

Con HyperGlass o Acrílico, el notch lleva el cristal de Notchi con el color de Rusty Files: parecido al suyo, no idéntico.

## Su privacidad

**Nada sale de su PC salvo la búsqueda de letras, y solo con el modo Letras puesto.** Notchi nunca pide permisos de administrador.

<details>
<summary><b>A qué se conecta, qué mira y qué guarda</b></summary>

- La única conexión que hace Notchi es a [LRCLIB](https://lrclib.net), para pedir la letra de una canción (título, artista, álbum y duración), y solo con el modo Letras puesto: entonces, la de cada canción nueva.
- Nunca pide permisos de administrador.
- Nunca guarda lo que escribe. Para enseñar Bloq Mayús y el idioma del teclado mira cada tecla y la deja pasar; con esos dos avisos apagados, no mira el teclado.
- La página Escritorios solo mira los escritorios mientras se ve, y los títulos de las ventanas no van al disco ni al registro de Notchi.
- Sus ajustes y datos se quedan en `%APPDATA%\Notchi`. Si no se pueden guardar (disco lleno, archivo de solo lectura…), Notchi lo avisa.

</details>

## Preguntas

<details>
<summary><b>¿Funciona con mi reproductor de música?</b></summary>

Si sale en los controles multimedia de Windows (los que hay sobre el volumen en la Configuración rápida), sí.
</details>

<details>
<summary><b>Pulso la canción y no va a su pestaña.</b></summary>

Notchi busca una pestaña que lleve en su nombre el título de lo que suena. Si no hay ninguna, trae la ventana del navegador y deja la pestaña como estaba; si dos se llaman igual, puede ir a la que no es. Probado con Edge, Chrome, Brave, Opera y Firefox. Las dos cosas se apagan en Configuración → Música y vídeo.
</details>

<details>
<summary><b>¿Cómo cambia de escritorio?</b></summary>

Pulsa por usted Win+Ctrl+flecha, así que se pasa por los escritorios de en medio. Si Windows no cambia, la página lo dice. Probado con Rusty Files como shell; con el Explorador de Windows, todavía no.
</details>

<details>
<summary><b>¿Por qué no salen temperaturas?</b></summary>

La del procesador y la velocidad de los ventiladores no se pueden leer sin permisos de administrador o un controlador, y Notchi no usa ninguno de los dos.
</details>

<details>
<summary><b>¿Gastan más los estilos de cristal?</b></summary>

Sí. El Esmerilado y el Líquido copian lo que hay detrás del notch y mantienen despierta la tarjeta gráfica: gastan bastante más memoria y algo de CPU mientras usa el PC. Los ligeros son Clásico, Ahumado y Claro.
</details>

<details>
<summary><b>¿Sale en mis capturas?</b></summary>

Sí, y al compartir pantalla, con el cristal tal como se ve donde Windows lo permite. Para que no salga, encienda **Ocultar en capturas** en Configuración → Apariencia; vale con cualquier estilo.
</details>

<details>
<summary><b>Tapa algo que tengo que pulsar.</b></summary>

Un clic derecho en el notch lo deja en una raya. También puede hacerlo más pequeño en Configuración → Pantalla o llevarlo a otra pantalla. Solo el notch coge el ratón; los clics de alrededor pasan.
</details>

<details>
<summary><b>Una traducción suena mal.</b></summary>

Casi todas son automáticas y nadie las ha revisado todavía. [Abra una issue](https://github.com/NiAlCa/notchi/issues) con el idioma, el texto que sale y cómo debería decir.
</details>

<details>
<summary><b>¿Cómo lo quito?</b></summary>

Rusty Files → Complementos → Notchi → Quitar. Sus ajustes se quedan en `%APPDATA%\Notchi`; borre esa carpeta si no los quiere.
</details>

¿Otra cosa, o algo no funciona? [Abra una issue](https://github.com/NiAlCa/notchi/issues).

## Licencia

[MIT](LICENSE). Si usa alguna parte de Notchi en su proyecto, tiene que conservar su aviso de licencia, que nombra a **NiAlCa** y a **Notchi** y enlaza aquí. En las imágenes, el notch y sus ventanas los pintó la propia app, con datos inventados; los fondos, las pantallas y el puntero se añadieron después.
